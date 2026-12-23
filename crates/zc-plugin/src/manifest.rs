//! API-1 `plugin.json` manifest types and strict hostile-input validation.
//!
//! The parser deliberately treats every manifest as untrusted. Structurally invalid
//! plugins fail closed; one malformed contribution is recorded in `skipped` while
//! every sibling contribution continues to load. Unknown keys inside objects that
//! this API understands are errors (rather than being silently dropped), except for
//! unknown top-level keys under `contributes`, which are explicitly skipped as the
//! format requires.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

use crate::pack::is_valid_pack_identifier;

pub const PLUGIN_FORMAT: &str = "zoidcraft-plugin";
pub const PLUGIN_API_VERSION: u32 = 1;
pub const PLUGIN_MANIFEST_FILENAME: &str = "plugin.json";
pub const MAX_PLUGIN_ID_LEN: usize = 96;
pub const MAX_CONTRIBUTION_ID_LEN: usize = 64;
pub const MAX_PLUGIN_TEXT_LEN: usize = 512;
pub const MAX_CONTRIBUTIONS_PER_KIND: usize = 512;
pub const MAX_PROPERTIES_PER_CONTRIBUTION: usize = 256;
pub const MAX_FUNCTION_PARAMS: usize = 32;
pub const MAX_FUNCTION_BODY_BYTES: usize = 64 * 1024;
pub const MAX_MODULE_NAME_LEN: usize = 64;
pub const MAX_IMPORTER_EXTENSIONS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PluginManifestError {
    #[error("invalid plugin manifest: {0}")]
    Invalid(String),
    #[error("unsupported plugin api {found}; this version supports api {supported}")]
    UnsupportedApi { found: String, supported: u32 },
}

fn invalid(msg: impl Into<String>) -> PluginManifestError {
    PluginManifestError::Invalid(msg.into())
}

/// One contribution that could not be loaded. The rest of the plugin still loads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedContribution {
    pub kind: String,
    pub id: String,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginPropertyType {
    Number,
    Vector2,
    Vector3,
    Color,
    Boolean,
    Choice,
    Text,
    Gradient,
    Curve,
    Asset,
    Layer,
}

impl PluginPropertyType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Vector2 => "vector2",
            Self::Vector3 => "vector3",
            Self::Color => "color",
            Self::Boolean => "boolean",
            Self::Choice => "choice",
            Self::Text => "text",
            Self::Gradient => "gradient",
            Self::Curve => "curve",
            Self::Asset => "asset",
            Self::Layer => "layer",
        }
    }
}

/// Shared property schema used by data and module contributions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginPropertySchema {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: PluginPropertyType,
    #[serde(default)]
    pub default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default)]
    pub animated: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub help: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

impl PluginPropertySchema {
    /// Clamps/coerces one authored value according to this schema. Wrong types fall
    /// back to the schema default exactly as the format promises.
    #[must_use]
    pub fn coerce_value(&self, value: &Value) -> Value {
        let mut out = if self.value_matches_type(value) {
            value.clone()
        } else {
            self.default.clone()
        };
        if self.kind == PluginPropertyType::Number
            && let Some(n) = out.as_f64()
        {
            let mut n = n;
            if let Some(min) = self.min {
                n = n.max(min);
            }
            if let Some(max) = self.max {
                n = n.min(max);
            }
            out = Value::from(n);
        }
        out
    }

    fn value_matches_type(&self, value: &Value) -> bool {
        match self.kind {
            PluginPropertyType::Number => value.as_f64().is_some_and(f64::is_finite),
            PluginPropertyType::Vector2 => value.as_array().is_some_and(|a| {
                a.len() == 2 && a.iter().all(|v| v.as_f64().is_some_and(f64::is_finite))
            }),
            PluginPropertyType::Vector3 => value.as_array().is_some_and(|a| {
                a.len() == 3 && a.iter().all(|v| v.as_f64().is_some_and(f64::is_finite))
            }),
            PluginPropertyType::Color => value.as_array().is_some_and(|a| {
                (3..=4).contains(&a.len())
                    && a.iter().all(|v| v.as_f64().is_some_and(f64::is_finite))
            }),
            PluginPropertyType::Boolean => value.is_boolean(),
            PluginPropertyType::Choice => value
                .as_str()
                .is_some_and(|s| self.options.iter().any(|o| o == s)),
            PluginPropertyType::Text | PluginPropertyType::Asset | PluginPropertyType::Layer => {
                value.is_string()
            }
            PluginPropertyType::Gradient | PluginPropertyType::Curve => value.is_object(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectContribution {
    pub id: String,
    pub name: String,
    pub category: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub shader: String,
    #[serde(default)]
    pub properties: Vec<PluginPropertySchema>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PresetKind {
    Clip,
    Effects,
    Shape,
    Text,
    Particles,
    Material,
    Easing,
    Export,
}

impl PresetKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clip => "clip",
            Self::Effects => "effects",
            Self::Shape => "shape",
            Self::Text => "text",
            Self::Particles => "particles",
            Self::Material => "material",
            Self::Easing => "easing",
            Self::Export => "export",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetContribution {
    pub id: String,
    pub name: String,
    pub kind: PresetKind,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeContribution {
    pub id: String,
    pub name: String,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FontContribution {
    pub id: String,
    pub name: String,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateContribution {
    pub id: String,
    pub name: String,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionContribution {
    pub name: String,
    pub params: Vec<String>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleCall {
    pub module: String,
    pub function: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ContributionRun {
    Module(ModuleCall),
    Macro { steps: String },
}

impl ContributionRun {
    #[must_use]
    pub const fn needs_module_runtime(&self) -> bool {
        matches!(self, Self::Module(_))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandContribution {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub properties: Vec<PluginPropertySchema>,
    pub run: ContributionRun,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeometryContribution {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub properties: Vec<PluginPropertySchema>,
    pub run: ModuleCall,
    #[serde(default)]
    pub uses_time: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImporterContribution {
    pub id: String,
    pub name: String,
    pub extensions: Vec<String>,
    pub run: ModuleCall,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioContribution {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub properties: Vec<PluginPropertySchema>,
    pub run: ModuleCall,
}

/// Validated API-1 contribution tables. Unknown kinds are represented only in
/// `skipped`; forward compatibility never blocks the rest of the plugin.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginContributions {
    #[serde(default)]
    pub effects: Vec<EffectContribution>,
    #[serde(default)]
    pub presets: Vec<PresetContribution>,
    #[serde(default)]
    pub themes: Vec<ThemeContribution>,
    #[serde(default)]
    pub fonts: Vec<FontContribution>,
    #[serde(default)]
    pub templates: Vec<TemplateContribution>,
    #[serde(default)]
    pub functions: Vec<FunctionContribution>,
    #[serde(default)]
    pub commands: Vec<CommandContribution>,
    #[serde(default)]
    pub geometry: Vec<GeometryContribution>,
    #[serde(default)]
    pub importers: Vec<ImporterContribution>,
    #[serde(default)]
    pub audio: Vec<AudioContribution>,
    #[serde(default)]
    pub skipped: Vec<SkippedContribution>,
}

impl PluginContributions {
    #[must_use]
    pub fn valid_count(&self) -> usize {
        self.effects.len()
            + self.presets.len()
            + self.themes.len()
            + self.fonts.len()
            + self.templates.len()
            + self.functions.len()
            + self.commands.len()
            + self.geometry.len()
            + self.importers.len()
            + self.audio.len()
    }

    #[must_use]
    pub fn module_requiring_count(&self) -> usize {
        self.commands
            .iter()
            .filter(|c| c.run.needs_module_runtime())
            .count()
            + self.geometry.len()
            + self.importers.len()
            + self.audio.len()
    }
}

/// Strictly validated API-1 plugin manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license: String,
    #[serde(default)]
    pub modules: BTreeMap<String, String>,
    #[serde(default)]
    pub contributes: PluginContributions,
}

impl PluginManifest {
    #[must_use]
    pub fn contribution_full_id(&self, contribution_id: &str) -> String {
        format!("{}/{contribution_id}", self.id)
    }
}

/// Validates the plugin id form: lower-case letters/digits/`-`, in one or more
/// `.`-separated non-empty parts.
#[must_use]
pub fn is_valid_plugin_id(id: &str) -> bool {
    if id.is_empty() || id.len() > MAX_PLUGIN_ID_LEN {
        return false;
    }
    id.split('.').all(is_valid_pack_identifier)
}

#[must_use]
pub fn is_valid_contribution_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_CONTRIBUTION_ID_LEN
        && id.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_lowercase()
                || b.is_ascii_digit()
                || b == b'-'
                || b == b'_'
                || (b == b'.' && i > 0)
        })
        && id
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && !id.contains("..")
        && !id.ends_with('.')
}

#[must_use]
pub fn is_valid_expression_identifier(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_lowercase()
                || b.is_ascii_uppercase()
                || b == b'_'
                || b == b'$'
                || (i > 0 && b.is_ascii_digit())
        })
        && id.bytes().next().is_some_and(|b| {
            b.is_ascii_lowercase() || b.is_ascii_uppercase() || b == b'_' || b == b'$'
        })
}

fn validate_semver(version: &str) -> bool {
    let (no_build, build) = version.split_once('+').unwrap_or((version, ""));
    if version.contains('+') && build.is_empty() {
        return false;
    }
    if !build.is_empty()
        && !build
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
    {
        return false;
    }
    let (core, pre) = no_build.split_once('-').unwrap_or((no_build, ""));
    if no_build.contains('-') && pre.is_empty() {
        return false;
    }
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3
        || !parts.iter().all(|p| {
            !p.is_empty()
                && p.bytes().all(|b| b.is_ascii_digit())
                && (*p == "0" || !p.starts_with('0'))
        })
    {
        return false;
    }
    pre.is_empty()
        || pre
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

fn req_str<'a>(obj: &'a Map<String, Value>, key: &str, path: &str) -> Result<&'a str, String> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{path}.{key} must be a non-empty string"))
}

fn opt_str(obj: &Map<String, Value>, key: &str, path: &str) -> Result<String, String> {
    match obj.get(key) {
        None => Ok(String::new()),
        Some(Value::String(s)) => Ok(s.trim().chars().take(MAX_PLUGIN_TEXT_LEN).collect()),
        Some(_) => Err(format!("{path}.{key} must be a string")),
    }
}

fn check_keys(obj: &Map<String, Value>, allowed: &[&str], path: &str) -> Result<(), String> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{path} has unknown key '{key}'"));
        }
    }
    Ok(())
}

fn valid_rel_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.starts_with('\\')
        && !path.contains('\\')
        && !path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
        && path.len() <= 512
}

fn parse_property(value: &Value, path: &str) -> Result<PluginPropertySchema, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| format!("{path} must be an object"))?;
    check_keys(
        obj,
        &[
            "id", "name", "type", "default", "min", "max", "step", "animated", "group", "help",
            "options",
        ],
        path,
    )?;
    let id = req_str(obj, "id", path)?;
    if !is_valid_contribution_id(id) {
        return Err(format!("{path}.id '{id}' is not a valid property id"));
    }
    let name = req_str(obj, "name", path)?.chars().take(128).collect();
    let type_raw = req_str(obj, "type", path)?;
    let kind = match type_raw {
        "number" => PluginPropertyType::Number,
        "vector2" => PluginPropertyType::Vector2,
        "vector3" => PluginPropertyType::Vector3,
        "color" => PluginPropertyType::Color,
        "boolean" => PluginPropertyType::Boolean,
        "choice" => PluginPropertyType::Choice,
        "text" => PluginPropertyType::Text,
        "gradient" => PluginPropertyType::Gradient,
        "curve" => PluginPropertyType::Curve,
        "asset" => PluginPropertyType::Asset,
        "layer" => PluginPropertyType::Layer,
        other => return Err(format!("{path}.type '{other}' is not supported")),
    };
    let default = obj.get("default").cloned().unwrap_or(Value::Null);
    let min = match obj.get("min") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("{path}.min must be a finite number"))?,
        ),
    };
    let max = match obj.get("max") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("{path}.max must be a finite number"))?,
        ),
    };
    let step = match obj.get("step") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|n| n.is_finite() && *n > 0.0)
                .ok_or_else(|| format!("{path}.step must be a positive finite number"))?,
        ),
    };
    if let (Some(min), Some(max)) = (min, max)
        && min > max
    {
        return Err(format!("{path}.min must be <= max"));
    }
    let animated = match obj.get("animated") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(format!("{path}.animated must be a boolean")),
    };
    let options = match obj.get("options") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let Some(s) = item.as_str() else {
                    return Err(format!("{path}.options entries must be strings"));
                };
                if s.is_empty() || s.len() > 128 {
                    return Err(format!("{path}.options entries must be 1..128 characters"));
                }
                out.push(s.to_owned());
            }
            out
        }
        Some(_) => return Err(format!("{path}.options must be an array")),
    };
    if kind == PluginPropertyType::Choice && options.is_empty() {
        return Err(format!("{path}.options is required for choice properties"));
    }
    if kind != PluginPropertyType::Choice && !options.is_empty() {
        return Err(format!(
            "{path}.options is only valid for choice properties"
        ));
    }
    let schema = PluginPropertySchema {
        id: id.to_owned(),
        name,
        kind,
        default,
        min,
        max,
        step,
        animated,
        group: opt_str(obj, "group", path)?,
        help: opt_str(obj, "help", path)?,
        options,
    };
    if obj.contains_key("default") && !schema.value_matches_type(&schema.default) {
        return Err(format!(
            "{path}.default does not match type '{}'",
            schema.kind.as_str()
        ));
    }
    if !obj.contains_key("default") {
        return Err(format!("{path}.default is required"));
    }
    Ok(schema)
}

fn parse_properties(
    obj: &Map<String, Value>,
    path: &str,
) -> Result<Vec<PluginPropertySchema>, String> {
    let Some(raw) = obj.get("properties") else {
        return Ok(Vec::new());
    };
    let arr = raw
        .as_array()
        .ok_or_else(|| format!("{path}.properties must be an array"))?;
    if arr.len() > MAX_PROPERTIES_PER_CONTRIBUTION {
        return Err(format!(
            "{path}.properties exceeds limit ({MAX_PROPERTIES_PER_CONTRIBUTION})"
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut seen = BTreeSet::new();
    for (i, item) in arr.iter().enumerate() {
        let prop = parse_property(item, &format!("{path}.properties[{i}]"))?;
        if !seen.insert(prop.id.clone()) {
            return Err(format!("{path}.properties has duplicate id '{}'", prop.id));
        }
        out.push(prop);
    }
    Ok(out)
}

fn parse_run(
    value: Option<&Value>,
    path: &str,
    allow_macro: bool,
) -> Result<ContributionRun, String> {
    let obj = value
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{path}.run must be an object"))?;
    check_keys(obj, &["module", "function", "steps"], path)?;
    let has_module = obj.contains_key("module") || obj.contains_key("function");
    let has_steps = obj.contains_key("steps");
    if has_module == has_steps {
        return Err(format!(
            "{path}.run must contain exactly one of module+function or steps"
        ));
    }
    if has_steps {
        if !allow_macro {
            return Err(format!("{path}.run.steps is only valid for commands"));
        }
        let steps = req_str(obj, "steps", path)?;
        if !valid_rel_path(steps) || !steps.ends_with(".json") {
            return Err(format!("{path}.run.steps must be a safe .json file path"));
        }
        return Ok(ContributionRun::Macro {
            steps: steps.to_owned(),
        });
    }
    let module = req_str(obj, "module", path)?;
    let function = req_str(obj, "function", path)?;
    if module.len() > MAX_MODULE_NAME_LEN || !is_valid_contribution_id(module) {
        return Err(format!("{path}.run.module '{module}' is invalid"));
    }
    if !is_valid_expression_identifier(function) {
        return Err(format!("{path}.run.function '{function}' is invalid"));
    }
    Ok(ContributionRun::Module(ModuleCall {
        module: module.to_owned(),
        function: function.to_owned(),
    }))
}

fn parse_module_call(value: Option<&Value>, path: &str) -> Result<ModuleCall, String> {
    match parse_run(value, path, false)? {
        ContributionRun::Module(call) => Ok(call),
        ContributionRun::Macro { .. } => unreachable!(),
    }
}

fn scan_expression_identifiers(src: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let bytes = src.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' || b == b'"' || b == b'`' {
            let quote = b;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = i.saturating_add(2);
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = i.saturating_add(2).min(bytes.len());
            continue;
        }
        let ident_start = b.is_ascii_alphabetic() || b == b'_' || b == b'$';
        if ident_start {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$')
            {
                i += 1;
            }
            if let Ok(s) = std::str::from_utf8(&bytes[start..i]) {
                out.insert(s.to_owned());
            }
            continue;
        }
        i += 1;
    }
    out
}

fn validate_function_ordering(functions: &[FunctionContribution]) -> Result<(), String> {
    let all_names: BTreeSet<&str> = functions.iter().map(|f| f.name.as_str()).collect();
    let mut available = BTreeSet::new();
    for function in functions {
        let idents = scan_expression_identifiers(&function.body);
        if idents.contains(&function.name) {
            return Err(format!(
                "function '{}' cannot reference itself (recursion is not allowed)",
                function.name
            ));
        }
        for name in &all_names {
            if idents.contains(*name) && !available.contains(*name) {
                return Err(format!(
                    "function '{}' references '{}' before it is defined",
                    function.name, name
                ));
            }
        }
        available.insert(function.name.as_str());
    }
    Ok(())
}

/// Parses and validates one API-1 manifest JSON value.
pub fn parse_plugin_manifest_value(value: &Value) -> Result<PluginManifest, PluginManifestError> {
    let obj = value
        .as_object()
        .ok_or_else(|| invalid("plugin.json must be a JSON object"))?;
    check_keys(
        obj,
        &[
            "format",
            "api",
            "id",
            "name",
            "version",
            "author",
            "description",
            "license",
            "modules",
            "contributes",
        ],
        "plugin.json",
    )
    .map_err(invalid)?;

    let format = req_str(obj, "format", "plugin.json").map_err(invalid)?;
    if format != PLUGIN_FORMAT {
        return Err(invalid(format!(
            "format must be '{PLUGIN_FORMAT}', got '{format}'"
        )));
    }
    match obj.get("api") {
        Some(Value::Number(n)) if n.as_u64() == Some(u64::from(PLUGIN_API_VERSION)) => {}
        Some(v) => {
            return Err(PluginManifestError::UnsupportedApi {
                found: v.to_string(),
                supported: PLUGIN_API_VERSION,
            });
        }
        None => return Err(invalid("plugin.json.api is required")),
    }

    let id = req_str(obj, "id", "plugin.json").map_err(invalid)?;
    if !is_valid_plugin_id(id) {
        return Err(invalid(format!(
            "id '{id}' must use lower-case letters, digits and '-' in dot-separated parts"
        )));
    }
    if id == "core" || id.starts_with("core.") {
        return Err(invalid("id 'core' is reserved"));
    }
    let name = req_str(obj, "name", "plugin.json").map_err(invalid)?;
    let version = req_str(obj, "version", "plugin.json").map_err(invalid)?;
    if !validate_semver(version) {
        return Err(invalid(format!(
            "version '{version}' must be semantic version x.y.z"
        )));
    }
    let author = req_str(obj, "author", "plugin.json").map_err(invalid)?;
    let description = opt_str(obj, "description", "plugin.json").map_err(invalid)?;
    let license = opt_str(obj, "license", "plugin.json").map_err(invalid)?;

    let modules = match obj.get("modules") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::Object(map)) => {
            if map.len() > 64 {
                return Err(invalid("modules exceeds limit (64)"));
            }
            let mut out = BTreeMap::new();
            for (name, path_val) in map {
                if name.len() > MAX_MODULE_NAME_LEN || !is_valid_contribution_id(name) {
                    return Err(invalid(format!("module name '{name}' is invalid")));
                }
                let Some(path) = path_val.as_str() else {
                    return Err(invalid(format!("modules.{name} must be a string path")));
                };
                if !valid_rel_path(path) || !path.ends_with(".wasm") {
                    return Err(invalid(format!("modules.{name} must be a safe .wasm path")));
                }
                out.insert(name.clone(), path.to_owned());
            }
            out
        }
        Some(_) => return Err(invalid("modules must be an object")),
    };

    let mut contributions = PluginContributions::default();
    if let Some(raw_contrib) = obj.get("contributes") {
        let contrib_obj = raw_contrib
            .as_object()
            .ok_or_else(|| invalid("contributes must be an object"))?;
        for (kind, raw_entries) in contrib_obj {
            let known = matches!(
                kind.as_str(),
                "effects"
                    | "presets"
                    | "themes"
                    | "fonts"
                    | "templates"
                    | "functions"
                    | "commands"
                    | "geometry"
                    | "importers"
                    | "audio"
            );
            if !known {
                contributions.skipped.push(SkippedContribution {
                    kind: kind.clone(),
                    id: kind.clone(),
                    reason: format!("unknown contribution kind '{kind}'"),
                });
                continue;
            }
            let Some(entries) = raw_entries.as_array() else {
                contributions.skipped.push(SkippedContribution {
                    kind: kind.clone(),
                    id: kind.clone(),
                    reason: format!("contributes.{kind} must be an array"),
                });
                continue;
            };
            if entries.len() > MAX_CONTRIBUTIONS_PER_KIND {
                contributions.skipped.push(SkippedContribution {
                    kind: kind.clone(),
                    id: kind.clone(),
                    reason: format!(
                        "contributes.{kind} exceeds limit ({MAX_CONTRIBUTIONS_PER_KIND})"
                    ),
                });
                continue;
            }
            for (index, entry) in entries.iter().enumerate() {
                let path = format!("contributes.{kind}[{index}]");
                let id_hint = entry
                    .as_object()
                    .and_then(|o| o.get("id").or_else(|| o.get("name")))
                    .and_then(Value::as_str)
                    .map_or_else(|| format!("#{index}"), str::to_owned);
                if let Err(reason) =
                    parse_contribution_entry(kind, entry, &path, &modules, &mut contributions)
                {
                    contributions.skipped.push(SkippedContribution {
                        kind: kind.clone(),
                        id: id_hint,
                        reason,
                    });
                }
            }
        }
    }

    if let Err(reason) = validate_function_ordering(&contributions.functions) {
        contributions.functions.clear();
        contributions.skipped.push(SkippedContribution {
            kind: "functions".to_owned(),
            id: "functions".to_owned(),
            reason,
        });
    }

    Ok(PluginManifest {
        id: id.to_owned(),
        name: name.chars().take(128).collect(),
        version: version.to_owned(),
        author: author.chars().take(128).collect(),
        description,
        license,
        modules,
        contributes: contributions,
    })
}

fn parse_contribution_entry(
    kind: &str,
    entry: &Value,
    path: &str,
    modules: &BTreeMap<String, String>,
    out: &mut PluginContributions,
) -> Result<String, String> {
    let obj = entry
        .as_object()
        .ok_or_else(|| format!("{path} must be an object"))?;
    let id = req_str(obj, "id", path).or_else(|_| {
        if kind == "functions" {
            req_str(obj, "name", path)
        } else {
            Err(format!("{path}.id is required"))
        }
    })?;
    // A function has a name instead of an id. It follows the rule for identifiers, checked below.
    if kind != "functions" && !is_valid_contribution_id(id) {
        return Err(format!("{path}.id '{id}' is invalid"));
    }
    let duplicate_in_kind = match kind {
        "effects" => out.effects.iter().any(|x| x.id == id),
        "presets" => out.presets.iter().any(|x| x.id == id),
        "themes" => out.themes.iter().any(|x| x.id == id),
        "fonts" => out.fonts.iter().any(|x| x.id == id),
        "templates" => out.templates.iter().any(|x| x.id == id),
        "functions" => out.functions.iter().any(|x| x.name == id),
        "commands" => out.commands.iter().any(|x| x.id == id),
        "geometry" => out.geometry.iter().any(|x| x.id == id),
        "importers" => out.importers.iter().any(|x| x.id == id),
        "audio" => out.audio.iter().any(|x| x.id == id),
        _ => false,
    };
    if duplicate_in_kind {
        return Err(format!("duplicate contribution id '{id}'"));
    }

    match kind {
        "effects" => {
            check_keys(
                obj,
                &[
                    "id",
                    "name",
                    "category",
                    "description",
                    "shader",
                    "properties",
                ],
                path,
            )?;
            let shader = req_str(obj, "shader", path)?;
            if !valid_rel_path(shader) || !shader.ends_with(".glsl") {
                return Err(format!("{path}.shader must be a safe .glsl path"));
            }
            out.effects.push(EffectContribution {
                id: id.to_owned(),
                name: req_str(obj, "name", path)?.chars().take(128).collect(),
                category: opt_str(obj, "category", path)?,
                description: opt_str(obj, "description", path)?,
                shader: shader.to_owned(),
                properties: parse_properties(obj, path)?,
            });
        }
        "presets" => {
            check_keys(obj, &["id", "name", "kind", "file"], path)?;
            let preset_kind = match req_str(obj, "kind", path)? {
                "clip" => PresetKind::Clip,
                "effects" => PresetKind::Effects,
                "shape" => PresetKind::Shape,
                "text" => PresetKind::Text,
                "particles" => PresetKind::Particles,
                "material" => PresetKind::Material,
                "easing" => PresetKind::Easing,
                "export" => PresetKind::Export,
                other => return Err(format!("{path}.kind '{other}' is not supported")),
            };
            let file = req_str(obj, "file", path)?;
            if !valid_rel_path(file) {
                return Err(format!("{path}.file must be a safe relative path"));
            }
            out.presets.push(PresetContribution {
                id: id.to_owned(),
                name: req_str(obj, "name", path)?.chars().take(128).collect(),
                kind: preset_kind,
                file: file.to_owned(),
            });
        }
        "themes" => {
            check_keys(obj, &["id", "name", "file"], path)?;
            let file = req_str(obj, "file", path)?;
            if !valid_rel_path(file) || !file.ends_with(".json") {
                return Err(format!("{path}.file must be a safe .json path"));
            }
            out.themes.push(ThemeContribution {
                id: id.to_owned(),
                name: req_str(obj, "name", path)?.chars().take(128).collect(),
                file: file.to_owned(),
            });
        }
        "fonts" => {
            check_keys(obj, &["id", "name", "file"], path)?;
            let file = req_str(obj, "file", path)?;
            let lower = file.to_ascii_lowercase();
            if !valid_rel_path(file)
                || !(lower.ends_with(".ttf") || lower.ends_with(".otf") || lower.ends_with(".ttc"))
            {
                return Err(format!("{path}.file must be a safe .ttf/.otf/.ttc path"));
            }
            out.fonts.push(FontContribution {
                id: id.to_owned(),
                name: req_str(obj, "name", path)?.chars().take(128).collect(),
                file: file.to_owned(),
            });
        }
        "templates" => {
            check_keys(obj, &["id", "name", "file"], path)?;
            let file = req_str(obj, "file", path)?;
            let lower = file.to_ascii_lowercase();
            if !valid_rel_path(file) || !(lower.ends_with(".zcraft") || lower.ends_with(".json")) {
                return Err(format!("{path}.file must be a safe .zcraft/.json path"));
            }
            out.templates.push(TemplateContribution {
                id: id.to_owned(),
                name: req_str(obj, "name", path)?.chars().take(128).collect(),
                file: file.to_owned(),
            });
        }
        "functions" => {
            check_keys(obj, &["name", "params", "body"], path)?;
            let name = req_str(obj, "name", path)?;
            if !is_valid_expression_identifier(name) {
                return Err(format!("{path}.name '{name}' is not a valid function name"));
            }
            let params_val = obj
                .get("params")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{path}.params must be an array"))?;
            if params_val.len() > MAX_FUNCTION_PARAMS {
                return Err(format!(
                    "{path}.params exceeds limit ({MAX_FUNCTION_PARAMS})"
                ));
            }
            let mut params = Vec::with_capacity(params_val.len());
            let mut seen = BTreeSet::new();
            for param in params_val {
                let Some(p) = param.as_str() else {
                    return Err(format!("{path}.params entries must be strings"));
                };
                if !is_valid_expression_identifier(p) {
                    return Err(format!("{path}.params entry '{p}' is invalid"));
                }
                if !seen.insert(p.to_owned()) {
                    return Err(format!("{path}.params duplicates '{p}'"));
                }
                params.push(p.to_owned());
            }
            let body = req_str(obj, "body", path)?;
            if body.len() > MAX_FUNCTION_BODY_BYTES {
                return Err(format!(
                    "{path}.body exceeds limit ({MAX_FUNCTION_BODY_BYTES} bytes)"
                ));
            }
            out.functions.push(FunctionContribution {
                name: name.to_owned(),
                params,
                body: body.to_owned(),
            });
        }
        "commands" => {
            check_keys(obj, &["id", "name", "properties", "run"], path)?;
            let run = parse_run(obj.get("run"), path, true)?;
            if let ContributionRun::Module(call) = &run
                && !modules.contains_key(&call.module)
            {
                return Err(format!(
                    "{path}.run.module '{}' is not declared in modules",
                    call.module
                ));
            }
            out.commands.push(CommandContribution {
                id: id.to_owned(),
                name: req_str(obj, "name", path)?.chars().take(128).collect(),
                properties: parse_properties(obj, path)?,
                run,
            });
        }
        "geometry" => {
            check_keys(obj, &["id", "name", "properties", "run", "usesTime"], path)?;
            let run = parse_module_call(obj.get("run"), path)?;
            if !modules.contains_key(&run.module) {
                return Err(format!(
                    "{path}.run.module '{}' is not declared in modules",
                    run.module
                ));
            }
            let uses_time = match obj.get("usesTime") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err(format!("{path}.usesTime must be a boolean")),
            };
            out.geometry.push(GeometryContribution {
                id: id.to_owned(),
                name: req_str(obj, "name", path)?.chars().take(128).collect(),
                properties: parse_properties(obj, path)?,
                run,
                uses_time,
            });
        }
        "importers" => {
            check_keys(obj, &["id", "name", "extensions", "run"], path)?;
            let run = parse_module_call(obj.get("run"), path)?;
            if !modules.contains_key(&run.module) {
                return Err(format!(
                    "{path}.run.module '{}' is not declared in modules",
                    run.module
                ));
            }
            let ext_arr = obj
                .get("extensions")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{path}.extensions must be an array"))?;
            if ext_arr.is_empty() || ext_arr.len() > MAX_IMPORTER_EXTENSIONS {
                return Err(format!(
                    "{path}.extensions must contain 1..{MAX_IMPORTER_EXTENSIONS} entries"
                ));
            }
            let mut extensions = Vec::with_capacity(ext_arr.len());
            for ext in ext_arr {
                let Some(e) = ext.as_str() else {
                    return Err(format!("{path}.extensions entries must be strings"));
                };
                let clean = e.trim().trim_start_matches('.').to_ascii_lowercase();
                if clean.is_empty()
                    || clean.len() > 16
                    || !clean.bytes().all(|b| b.is_ascii_alphanumeric())
                {
                    return Err(format!("{path}.extensions entry '{e}' is invalid"));
                }
                if !extensions.contains(&clean) {
                    extensions.push(clean);
                }
            }
            out.importers.push(ImporterContribution {
                id: id.to_owned(),
                name: req_str(obj, "name", path)?.chars().take(128).collect(),
                extensions,
                run,
            });
        }
        "audio" => {
            check_keys(obj, &["id", "name", "properties", "run"], path)?;
            let run = parse_module_call(obj.get("run"), path)?;
            if !modules.contains_key(&run.module) {
                return Err(format!(
                    "{path}.run.module '{}' is not declared in modules",
                    run.module
                ));
            }
            out.audio.push(AudioContribution {
                id: id.to_owned(),
                name: req_str(obj, "name", path)?.chars().take(128).collect(),
                properties: parse_properties(obj, path)?,
                run,
            });
        }
        other => return Err(format!("unknown contribution kind '{other}'")),
    }
    Ok(id.to_owned())
}

/// Parses `plugin.json` bytes with a 1 MiB manifest size guard.
pub fn parse_plugin_manifest_bytes(bytes: &[u8]) -> Result<PluginManifest, PluginManifestError> {
    if bytes.len() > 1024 * 1024 {
        return Err(invalid("plugin.json exceeds 1 MiB"));
    }
    let value: Value =
        serde_json::from_slice(bytes).map_err(|e| invalid(format!("invalid JSON: {e}")))?;
    parse_plugin_manifest_value(&value)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn base_manifest() -> Value {
        json!({
            "format": "zoidcraft-plugin",
            "api": 1,
            "id": "acme.starter",
            "name": "Starter",
            "version": "1.0.0",
            "author": "Acme",
            "contributes": {
                "functions": [
                    {"name":"one","params":[],"body":"1"},
                    {"name":"two","params":[],"body":"one() + 1"}
                ]
            }
        })
    }

    #[test]
    fn valid_minimal_manifest_parses() {
        let manifest = parse_plugin_manifest_value(&base_manifest()).unwrap();
        assert_eq!(manifest.id, "acme.starter");
        assert_eq!(manifest.contributes.functions.len(), 2);
    }

    #[test]
    fn hostile_unknown_api_fails_entire_plugin() {
        let mut v = base_manifest();
        v["api"] = json!(2);
        assert!(matches!(
            parse_plugin_manifest_value(&v),
            Err(PluginManifestError::UnsupportedApi { .. })
        ));
    }

    #[test]
    fn unknown_manifest_key_is_not_silently_dropped() {
        let mut v = base_manifest();
        v["contributes"]["effects"] = json!([]);
        v["effectz"] = json!([]);
        assert!(parse_plugin_manifest_value(&v).is_err());
    }

    #[test]
    fn unknown_contribution_kind_is_skipped_not_fatal() {
        let mut v = base_manifest();
        v["contributes"]["futureThings"] = json!([{"id":"x"}]);
        let m = parse_plugin_manifest_value(&v).unwrap();
        assert_eq!(m.contributes.skipped.len(), 1);
        assert_eq!(m.contributes.functions.len(), 2);
    }

    #[test]
    fn broken_contribution_is_skipped_and_sibling_loads() {
        let mut v = base_manifest();
        v["contributes"]["themes"] = json!([
            {"id":"bad","name":"Bad","file":"../evil.json"},
            {"id":"good","name":"Good","file":"good.json"}
        ]);
        let m = parse_plugin_manifest_value(&v).unwrap();
        assert_eq!(m.contributes.themes.len(), 1);
        assert_eq!(m.contributes.themes[0].id, "good");
        assert!(m.contributes.skipped.iter().any(|s| s.id == "bad"));
    }

    #[test]
    fn function_recursion_and_forward_refs_are_rejected() {
        let mut v = base_manifest();
        v["contributes"]["functions"] = json!([
            {"name":"a","params":[],"body":"b()"},
            {"name":"b","params":[],"body":"1"}
        ]);
        let m = parse_plugin_manifest_value(&v).unwrap();
        assert!(m.contributes.functions.is_empty());
        assert!(!m.contributes.skipped.is_empty());

        v["contributes"]["functions"] = json!([
            {"name":"a","params":[],"body":"a()"}
        ]);
        let m = parse_plugin_manifest_value(&v).unwrap();
        assert!(m.contributes.functions.is_empty());
    }

    #[test]
    fn choice_property_requires_options_and_default_match() {
        let mut v = base_manifest();
        v["contributes"]["commands"] = json!([{
            "id":"x",
            "name":"X",
            "properties":[{"id":"mode","name":"Mode","type":"choice","default":"a","options":["a","b"]}],
            "run":{"steps":"steps.json"}
        }]);
        let m = parse_plugin_manifest_value(&v).unwrap();
        assert_eq!(m.contributes.commands.len(), 1);

        v["contributes"]["commands"] = json!([{
            "id":"x",
            "name":"X",
            "properties":[{"id":"mode","name":"Mode","type":"choice","default":"z","options":["a","b"]}],
            "run":{"steps":"steps.json"}
        }]);
        let m = parse_plugin_manifest_value(&v).unwrap();
        assert!(m.contributes.commands.is_empty());
        assert!(!m.contributes.skipped.is_empty());
    }
}
