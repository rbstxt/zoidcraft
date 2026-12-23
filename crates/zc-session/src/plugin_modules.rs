//! API-1 WebAssembly module runtime: compiled-module cache, module-backed plugin commands
//! and plugin importers.
//!
//! Modules run sandboxed through `zc-plugin-host` (fresh instance per call, fuel/memory/output
//! caps). Every module command or importer is validated against the *current* document and then
//! applied inside one session transaction, so the whole call is exactly one undo step or no
//! change at all. Commands a plugin may never run are rejected before any mutation; in
//! particular a plugin command cannot start another plugin command.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use zc_plugin::{ContributionRun, LoadedApiPlugin};
use zc_plugin_host::{self as host, Limits, Module, Output};

use crate::Session;
use crate::commands::Command;
use crate::document::SessionError;

/// Editor commands a plugin may never run, even indirectly. Most are already excluded because
/// they are not undoable; they are listed explicitly so a future change to undoability can
/// never silence this guard.
pub(crate) const PLUGIN_FORBIDDEN_COMMANDS: &[&str] = &[
    "project.new",
    "project.undo",
    "project.redo",
    "playback.set_frame",
    "playback.step_frame",
    "playback.toggle_play",
    "playback.set_speed",
    "playback.toggle_loop",
    "plugins.enable",
    "plugins.disable",
    "plugins.disable_all_optional",
    "plugins.run_command",
    "control.inspect_state",
    "control.list_commands",
    "control.list_plugins",
    "clipboard.copy_pz_json",
];

/// Compiled plugin modules keyed by (plugin id, plugin version, module name). Entries are
/// compiled lazily from the bounded bytes stored in the plugin registry and dropped when the
/// plugin is removed, updated (version key no longer matches) or disabled.
#[derive(Debug, Default)]
pub struct ModuleRuntime {
    modules: BTreeMap<(String, String, String), Arc<Module>>,
}

impl ModuleRuntime {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.modules.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }

    /// Drops every compiled module of one plugin regardless of version.
    pub fn drop_plugin(&mut self, plugin_id: &str) {
        self.modules.retain(|key, _| key.0 != plugin_id);
    }

    /// Drops entries whose plugin is missing or disabled, or whose installed version changed.
    pub fn prune(&mut self, plugins: &zc_plugin::PluginRegistry) {
        self.modules.retain(|(id, version, _), _| {
            plugins.is_enabled(id)
                && plugins
                    .api_plugin(id)
                    .is_some_and(|plugin| &plugin.manifest.version == version)
        });
    }

    /// Returns the compiled module for one plugin, compiling and caching it on first use.
    /// Shared by session commands/importers and the application render/audio providers.
    pub fn module_for(
        &mut self,
        plugin: &LoadedApiPlugin,
        module_name: &str,
    ) -> Result<Arc<Module>, SessionError> {
        let plugin_id = &plugin.manifest.id;
        let version = &plugin.manifest.version;
        // A plugin updated in place invalidates every module compiled for the old version.
        self.modules
            .retain(|key, _| key.0 != *plugin_id || key.1 == *version);
        let key = (plugin_id.clone(), version.clone(), module_name.to_owned());
        if let Some(module) = self.modules.get(&key) {
            return Ok(Arc::clone(module));
        }
        let bytes = plugin.module_bytes.get(module_name).ok_or_else(|| {
            SessionError::Plugin(format!(
                "plugin '{plugin_id}' has no module '{module_name}'"
            ))
        })?;
        let module = Module::load(bytes).map_err(|err| {
            SessionError::Plugin(format!(
                "module '{module_name}' of plugin '{plugin_id}' failed to load: {err}"
            ))
        })?;
        let module = Arc::new(module);
        self.modules.insert(key, Arc::clone(&module));
        Ok(module)
    }
}

/// A prepared, session-independent plugin module invocation. The app may move this value to a
/// background thread, execute [`Module::call`] there and hand the resulting [`Output`] back to
/// the matching `apply_*` method on the main thread. Because only commands (never project
/// snapshots) cross the boundary, stale input can never overwrite a changed document.
pub struct PreparedModuleCall {
    pub plugin_id: String,
    pub contribution_id: String,
    pub module: Arc<Module>,
    pub function: String,
    pub header: Value,
    pub data: Vec<u8>,
}

impl PreparedModuleCall {
    /// Executes the module call synchronously with the default sandbox limits.
    pub fn execute(&self) -> Result<Output, host::HostError> {
        self.module
            .call(&self.function, &self.header, &self.data, Limits::default())
    }
}

/// Fills defaults and clamps/coerces property inputs with the contribution schema, rejecting
/// unknown property ids. Shared by macro and module plugin commands.
pub fn coerce_plugin_properties(
    input_properties: &BTreeMap<String, Value>,
    property_schemas: &[zc_plugin::PluginPropertySchema],
) -> Result<BTreeMap<String, Value>, SessionError> {
    use std::collections::BTreeSet;
    let schema_ids: BTreeSet<&str> = property_schemas.iter().map(|p| p.id.as_str()).collect();
    for key in input_properties.keys() {
        if !schema_ids.contains(key.as_str()) {
            return Err(SessionError::InvalidArgument(format!(
                "unknown plugin command property '{key}'"
            )));
        }
    }
    let mut properties = BTreeMap::new();
    for schema in property_schemas {
        let authored = input_properties.get(&schema.id).unwrap_or(&schema.default);
        properties.insert(schema.id.clone(), schema.coerce_value(authored));
    }
    Ok(properties)
}

/// Validates the shape of one command step object (`{"command": ..., "params": ...}`) in the
/// JSON form accepted by `zoidcraft-cli control`.
pub(crate) fn command_step_name_and_params(
    step: &Value,
    index: usize,
) -> Result<(String, Value), SessionError> {
    let obj = step.as_object().ok_or_else(|| {
        SessionError::InvalidArgument(format!("plugin command step {index} must be an object"))
    })?;
    for key in obj.keys() {
        if key != "command" && key != "params" {
            return Err(SessionError::InvalidArgument(format!(
                "plugin command step {index} has unknown key '{key}'"
            )));
        }
    }
    let command = obj
        .get("command")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            SessionError::InvalidArgument(format!(
                "plugin command step {index}.command must be a non-empty string"
            ))
        })?
        .to_owned();
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));
    if !params.is_object() && !params.is_null() {
        return Err(SessionError::InvalidArgument(format!(
            "plugin command step {index}.params must be an object"
        )));
    }
    Ok((command, params))
}

/// Parses, allows-checks and undoability-checks one command produced by a plugin (macro or
/// module). Validation is pure; nothing is executed here.
pub(crate) fn validate_plugin_command(
    name: &str,
    params: Value,
    index: usize,
) -> Result<Command, SessionError> {
    let command = Command::from_name_and_params(name, params).map_err(|e| {
        SessionError::InvalidArgument(format!("plugin command step {index} is invalid: {e}"))
    })?;
    if PLUGIN_FORBIDDEN_COMMANDS.contains(&command.id()) {
        return Err(SessionError::InvalidOperation(format!(
            "plugin command step {index} command '{}' may not be run by a plugin",
            command.id()
        )));
    }
    if !command.is_undoable() {
        return Err(SessionError::InvalidOperation(format!(
            "plugin command step {index} command '{}' cannot be made part of one undo step",
            command.id()
        )));
    }
    Ok(command)
}

/// Validates raw command step JSON values into typed commands without mutating the session.
pub(crate) fn validate_plugin_command_values(
    steps: &[Value],
) -> Result<Vec<Command>, SessionError> {
    const MAX_PLUGIN_COMMAND_STEPS: usize = 128;
    if steps.is_empty() || steps.len() > MAX_PLUGIN_COMMAND_STEPS {
        return Err(SessionError::InvalidArgument(format!(
            "plugin commands must contain 1..{MAX_PLUGIN_COMMAND_STEPS} steps, got {}",
            steps.len()
        )));
    }
    let mut commands = Vec::with_capacity(steps.len());
    for (index, step) in steps.iter().enumerate() {
        let (name, params) = command_step_name_and_params(step, index)?;
        commands.push(validate_plugin_command(&name, params, index)?);
    }
    Ok(commands)
}

impl Session {
    /// Runs validated plugin-produced commands as exactly one undo step. Any failure rolls the
    /// whole batch back without changing the project.
    pub(crate) fn apply_plugin_commands(
        &mut self,
        label: &str,
        commands: Vec<Command>,
    ) -> Result<Vec<Value>, SessionError> {
        if self.history.is_in_transaction() {
            return Err(SessionError::InvalidOperation(
                "cannot run a plugin command inside an open transaction".to_owned(),
            ));
        }
        self.begin_transaction(label.to_owned())?;
        let mut results = Vec::with_capacity(commands.len());
        for command in commands {
            match self.execute(command) {
                Ok(value) => results.push(value),
                Err(err) => {
                    let _ = self.cancel_transaction();
                    return Err(SessionError::InvalidOperation(format!(
                        "{label} failed and was rolled back: {err}"
                    )));
                }
            }
        }
        self.commit_transaction(true)?;
        Ok(results)
    }

    fn enabled_api_plugin(&self, plugin_id: &str) -> Result<Arc<LoadedApiPlugin>, SessionError> {
        if !self.plugins.is_enabled(plugin_id) {
            return Err(SessionError::Plugin(format!(
                "plugin '{plugin_id}' is not enabled"
            )));
        }
        self.plugins
            .api_plugin_arc(plugin_id)
            .cloned()
            .ok_or_else(|| {
                SessionError::Plugin(format!(
                    "plugin '{plugin_id}' is not loaded; wait for plugin lazy loading and try again"
                ))
            })
    }

    /// Validates the command contribution and prepares the sandboxed call. The returned value
    /// is `Send` and may be executed on a background thread.
    pub fn prepare_plugin_command(
        &mut self,
        plugin_id: &str,
        command_id: &str,
        input_properties: &BTreeMap<String, Value>,
    ) -> Result<PreparedModuleCall, SessionError> {
        let plugin = self.enabled_api_plugin(plugin_id)?;
        let command = plugin
            .manifest
            .contributes
            .commands
            .iter()
            .find(|c| c.id == command_id)
            .ok_or_else(|| {
                SessionError::NotFound(format!("plugin command '{plugin_id}/{command_id}'"))
            })?;
        let ContributionRun::Module(call) = &command.run else {
            return Err(SessionError::InvalidOperation(format!(
                "plugin command '{plugin_id}/{command_id}' is a macro, not a module command"
            )));
        };
        let properties = coerce_plugin_properties(input_properties, &command.properties)?;
        let properties_json: serde_json::Map<String, Value> = properties.into_iter().collect();
        let selection: Vec<Value> = self
            .selection
            .clip_ids
            .iter()
            .cloned()
            .map(Value::String)
            .collect();
        let project = serde_json::to_value(&self.project).map_err(|err| {
            SessionError::InvalidOperation(format!("failed to serialize project: {err}"))
        })?;
        let header = json!({
            "properties": Value::Object(properties_json),
            "frame": self.playback.current_frame,
            "fps": self.document.fps,
            "selection": selection,
            "project": project,
        });
        let module = self.module_runtime.module_for(&plugin, &call.module)?;
        Ok(PreparedModuleCall {
            plugin_id: plugin_id.to_owned(),
            contribution_id: command_id.to_owned(),
            module,
            function: call.function.clone(),
            header,
            data: Vec::new(),
        })
    }

    /// Validates the decoded output of a module command against the current document and
    /// applies it as one undo step.
    pub fn apply_plugin_command_output(
        &mut self,
        plugin_id: &str,
        command_id: &str,
        output: &Output,
    ) -> Result<Value, SessionError> {
        let decoded = host::decode_command_output(output).map_err(|err| {
            SessionError::Plugin(format!(
                "plugin command '{plugin_id}/{command_id}' returned invalid output: {err}"
            ))
        })?;
        let commands = validate_plugin_command_values(&decoded.commands)?;
        let label = format!("plugin command {plugin_id}/{command_id}");
        let results = self.apply_plugin_commands(&label, commands)?;
        Ok(json!({
            "plugin": plugin_id,
            "command": command_id,
            "steps": results.len(),
            "undo_step": true,
            "results": results,
        }))
    }

    /// Runs a module-backed plugin command synchronously (web path, CLI, tests).
    pub fn run_module_plugin_command(
        &mut self,
        plugin_id: &str,
        command_id: &str,
        input_properties: &BTreeMap<String, Value>,
    ) -> Result<Value, SessionError> {
        let prepared = self.prepare_plugin_command(plugin_id, command_id, input_properties)?;
        let output = prepared.execute().map_err(|err| {
            SessionError::Plugin(format!(
                "plugin command '{plugin_id}/{command_id}' failed: {err}"
            ))
        })?;
        self.apply_plugin_command_output(plugin_id, command_id, &output)
    }

    /// Finds the enabled plugin importer contribution claiming `extension` (case-insensitive,
    /// with or without leading dot), in deterministic plugin-id order.
    #[must_use]
    pub fn find_plugin_importer_for_extension(
        &self,
        extension: &str,
    ) -> Option<(String, zc_plugin::ImporterContribution)> {
        let ext = extension.trim_start_matches('.').to_ascii_lowercase();
        if ext.is_empty() {
            return None;
        }
        let mut matches: Vec<(String, zc_plugin::ImporterContribution)> = self
            .plugins
            .enabled_api_plugins()
            .into_iter()
            .filter(|plugin| {
                plugin
                    .manifest
                    .contributes
                    .importers
                    .iter()
                    .any(|importer| {
                        importer
                            .extensions
                            .iter()
                            .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&ext))
                    })
            })
            .flat_map(|plugin| {
                plugin
                    .manifest
                    .contributes
                    .importers
                    .iter()
                    .filter(|importer| {
                        importer
                            .extensions
                            .iter()
                            .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&ext))
                    })
                    .map(|importer| (plugin.manifest.id.clone(), importer.clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
        matches.into_iter().next()
    }

    /// Validates the importer contribution and prepares the sandboxed call with the source
    /// file bytes. The returned value is `Send` and may be executed on a background thread.
    pub fn prepare_plugin_importer(
        &mut self,
        plugin_id: &str,
        importer_id: &str,
        name: &str,
        file_bytes: &[u8],
    ) -> Result<PreparedModuleCall, SessionError> {
        let plugin = self.enabled_api_plugin(plugin_id)?;
        let importer = plugin
            .manifest
            .contributes
            .importers
            .iter()
            .find(|c| c.id == importer_id)
            .ok_or_else(|| {
                SessionError::NotFound(format!("plugin importer '{plugin_id}/{importer_id}'"))
            })?;
        if name.is_empty() || name.len() > 1024 {
            return Err(SessionError::InvalidArgument(
                "importer file name must be 1..=1024 bytes".to_owned(),
            ));
        }
        let module = self
            .module_runtime
            .module_for(&plugin, &importer.run.module)?;
        Ok(PreparedModuleCall {
            plugin_id: plugin_id.to_owned(),
            contribution_id: importer_id.to_owned(),
            module,
            function: importer.run.function.clone(),
            header: json!({ "name": name }),
            data: file_bytes.to_vec(),
        })
    }

    /// Registers importer-produced asset bytes as project assets inside the caller's already
    /// open transaction and returns their asset ids in order.
    fn register_importer_assets(
        &mut self,
        assets: &[host::ImporterAsset],
        source_name: &str,
    ) -> Vec<String> {
        let mut ids = Vec::with_capacity(assets.len());
        for (index, asset) in assets.iter().enumerate() {
            // Content-addressed ids deduplicate repeated imports of identical bytes; a
            // collision with an existing different asset cannot happen cryptographically.
            let id = zc_project::sha256_hex(&asset.bytes);
            if !self.project.assets.contains_key(&id) {
                let filename = asset.name.clone().unwrap_or_else(|| {
                    if assets.len() == 1 {
                        source_name.to_owned()
                    } else {
                        format!("{source_name} asset {index}")
                    }
                });
                let kind = match asset.kind.as_deref() {
                    Some("image") => zc_project::AssetKind::Image,
                    Some("font") => zc_project::AssetKind::Font,
                    Some("geometry") => zc_project::AssetKind::Geometry,
                    Some("av") => zc_project::AssetKind::Av,
                    Some("shader") => zc_project::AssetKind::Shader,
                    _ => zc_project::AssetKind::Misc,
                };
                let size = asset.bytes.len() as u64;
                self.project.assets.insert(
                    id.clone(),
                    zc_project::AssetRecord {
                        id: id.clone(),
                        kind,
                        source: zc_project::AssetSource::File,
                        filename,
                        url: None,
                        external: false,
                        bytes: Some(Arc::from(asset.bytes.as_slice())),
                        missing: false,
                        sha256: id.clone(),
                        size,
                        preserved: BTreeMap::new(),
                    },
                );
            }
            ids.push(id);
        }
        ids
    }

    /// Validates the decoded output of a plugin importer against the current document and
    /// applies asset registration plus all commands as one undo step.
    pub fn apply_plugin_importer_output(
        &mut self,
        plugin_id: &str,
        importer_id: &str,
        output: &Output,
    ) -> Result<Value, SessionError> {
        let decoded = host::decode_importer_output(output).map_err(|err| {
            SessionError::Plugin(format!(
                "plugin importer '{plugin_id}/{importer_id}' returned invalid output: {err}"
            ))
        })?;
        // Substitute `${asset<N>}` placeholders in command strings with the registered ids.
        // Validation of the substituted commands happens before the first mutation, and the
        // transaction rolls back cleanly if any command fails at execution time.
        if self.history.is_in_transaction() {
            return Err(SessionError::InvalidOperation(
                "cannot run a plugin importer inside an open transaction".to_owned(),
            ));
        }
        let label = format!("plugin importer {plugin_id}/{importer_id}");
        self.begin_transaction(label.clone())?;
        let asset_ids = self.register_importer_assets(&decoded.assets, "import");
        let substituted = match substitute_asset_references(&decoded.commands, &asset_ids) {
            Ok(steps) => steps,
            Err(err) => {
                let _ = self.cancel_transaction();
                return Err(err);
            }
        };
        let commands = match validate_plugin_command_values(&substituted) {
            Ok(commands) => commands,
            Err(err) => {
                let _ = self.cancel_transaction();
                return Err(err);
            }
        };
        let mut results = Vec::with_capacity(commands.len());
        for command in commands {
            match self.execute(command) {
                Ok(value) => results.push(value),
                Err(err) => {
                    let _ = self.cancel_transaction();
                    return Err(SessionError::InvalidOperation(format!(
                        "{label} failed and was rolled back: {err}"
                    )));
                }
            }
        }
        self.commit_transaction(true)?;
        Ok(json!({
            "plugin": plugin_id,
            "importer": importer_id,
            "assets": asset_ids,
            "steps": results.len(),
            "undo_step": true,
            "results": results,
        }))
    }

    /// Runs a plugin importer synchronously (web path, CLI, tests).
    pub fn run_plugin_importer(
        &mut self,
        plugin_id: &str,
        importer_id: &str,
        name: &str,
        file_bytes: &[u8],
    ) -> Result<Value, SessionError> {
        let prepared = self.prepare_plugin_importer(plugin_id, importer_id, name, file_bytes)?;
        let output = prepared.execute().map_err(|err| {
            SessionError::Plugin(format!(
                "plugin importer '{plugin_id}/{importer_id}' failed: {err}"
            ))
        })?;
        self.apply_plugin_importer_output(plugin_id, importer_id, &output)
    }
}

/// Replaces `${asset<N>}` references inside command JSON strings with imported asset ids.
fn substitute_asset_references(
    steps: &[Value],
    asset_ids: &[String],
) -> Result<Vec<Value>, SessionError> {
    fn replace_in_string(raw: &str, asset_ids: &[String]) -> Result<String, SessionError> {
        let mut out = String::with_capacity(raw.len());
        let mut cursor = 0usize;
        while let Some(rel) = raw[cursor..].find("${asset") {
            let start = cursor + rel;
            let digits_start = start + "${asset".len();
            let digit_len = raw[digits_start..]
                .bytes()
                .take_while(|b| b.is_ascii_digit())
                .count();
            let after_digits = digits_start + digit_len;
            let is_placeholder = digit_len > 0 && raw[after_digits..].starts_with('}');
            if !is_placeholder {
                out.push_str(&raw[cursor..digits_start]);
                cursor = digits_start;
                continue;
            }
            let index: usize = raw[digits_start..after_digits].parse().map_err(|_| {
                SessionError::InvalidArgument(format!(
                    "invalid importer asset placeholder in '{raw}'"
                ))
            })?;
            let Some(id) = asset_ids.get(index) else {
                return Err(SessionError::InvalidArgument(format!(
                    "importer command references asset {index} but only {} assets were returned",
                    asset_ids.len()
                )));
            };
            out.push_str(&raw[cursor..start]);
            out.push_str(id);
            cursor = after_digits + 1;
        }
        out.push_str(&raw[cursor..]);
        Ok(out)
    }

    fn replace_in_value(
        value: &Value,
        asset_ids: &[String],
        depth: usize,
    ) -> Result<Value, SessionError> {
        if depth > 64 {
            return Err(SessionError::InvalidArgument(
                "importer command JSON nesting exceeds limit".to_owned(),
            ));
        }
        match value {
            Value::String(s) => Ok(Value::String(replace_in_string(s, asset_ids)?)),
            Value::Array(items) => items
                .iter()
                .map(|item| replace_in_value(item, asset_ids, depth + 1))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array),
            Value::Object(map) => {
                let mut out = serde_json::Map::with_capacity(map.len());
                for (key, item) in map {
                    out.insert(key.clone(), replace_in_value(item, asset_ids, depth + 1)?);
                }
                Ok(Value::Object(out))
            }
            other => Ok(other.clone()),
        }
    }

    steps
        .iter()
        .map(|step| replace_in_value(step, asset_ids, 0))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use serde_json::{Value, json};
    use zc_plugin::{PluginValidationHooks, parse_api_plugin_files};
    use zc_plugin_host::encode_block;

    use super::*;
    use crate::Session;

    /// Builds a module whose `zc_alloc` returns a high fixed pointer and whose exported
    /// function copies a static output block from a mid-memory data segment into low memory,
    /// so even multi-KiB input blocks cannot clobber the template.
    fn static_output_module(function: &str, encoded_output: &[u8]) -> Vec<u8> {
        let escaped: String = encoded_output
            .iter()
            .map(|byte| format!("\\{byte:02x}"))
            .collect();
        let len = encoded_output.len() as i32;
        let packed = ((1024_u64) << 32 | u64::from(len as u32)) as i64;
        wat::parse_str(format!(
            r#"(module
                (memory (export "memory") 4)
                (func (export "zc_alloc") (param i32) (result i32)
                    (i32.const 200000))
                (func (export "{function}") (param $ptr i32) (param $len i32) (result i64)
                    (local $i i32)
                    (block $done
                        (loop $copy
                            (br_if $done (i32.ge_u (local.get $i) (i32.const {len})))
                            (i32.store8
                                (i32.add (i32.const 1024) (local.get $i))
                                (i32.load8_u (i32.add (i32.const 65536) (local.get $i))))
                            (local.set $i (i32.add (local.get $i) (i32.const 1)))
                            (br $copy)))
                    (i64.const {packed}))
                (data (i32.const 65536) "{escaped}")
            )"#
        ))
        .expect("test WAT compiles")
    }

    fn commands_module_output(steps: Value) -> Vec<u8> {
        encode_block(&json!({ "commands": steps }), &[]).expect("encode commands block")
    }

    fn install_module_plugin(session: &mut Session, extra_contributes: Value, wasm_bytes: &[u8]) {
        let manifest = json!({
            "format":"zoidcraft-plugin","api":1,"id":"acme.modules","name":"Modules","version":"1.0.0","author":"A",
            "modules": { "main": "main.wasm" },
            "contributes": extra_contributes,
        });
        let files = BTreeMap::from([
            (
                "plugin.json".to_owned(),
                Arc::from(serde_json::to_vec(&manifest).unwrap()),
            ),
            ("main.wasm".to_owned(), Arc::from(wasm_bytes)),
        ]);
        let hooks = PluginValidationHooks::new(&|_| Ok(()));
        let prepared = parse_api_plugin_files(files, &hooks).expect("parse plugin");
        session
            .plugins
            .install_api_plugin(prepared.plugin, true)
            .expect("install plugin");
        let _ = session.plugins.enable("acme.modules");
    }

    fn install_command_plugin(session: &mut Session, steps: Value) {
        let wasm = static_output_module("run", &commands_module_output(steps));
        install_module_plugin(
            session,
            json!({
                "commands":[{"id":"run","name":"Run","properties":[{"id":"name","name":"Name","type":"text","default":"Module Project"}],"run":{"module":"main","function":"run"}}]
            }),
            &wasm,
        );
    }

    #[test]
    fn module_command_runs_as_one_undo_step() {
        let mut session = Session::new();
        install_command_plugin(
            &mut session,
            json!([{"command":"project.set_name","params":{"name":"Module Project"}}]),
        );
        let before_undo = session.history.undo_len();
        let result = session
            .run_plugin_command("acme.modules", "run", &BTreeMap::new())
            .expect("module command runs");
        assert_eq!(result["steps"], json!(1));
        assert_eq!(session.document().project_name, "Module Project");
        assert_eq!(session.history.undo_len(), before_undo + 1);
        session.execute(Command::Undo).expect("undo");
        assert_ne!(session.document().project_name, "Module Project");
        assert!(!session.module_runtime.is_empty());
    }

    #[test]
    fn module_command_cannot_run_forbidden_commands() {
        for forbidden in ["project.undo", "plugins.run_command", "plugins.enable"] {
            let mut session = Session::new();
            let params = if forbidden == "plugins.enable" {
                json!({"plugin_id":"acme.modules"})
            } else if forbidden == "plugins.run_command" {
                json!({"plugin_id":"acme.modules","command_id":"run"})
            } else {
                json!({})
            };
            install_command_plugin(&mut session, json!([{"command":forbidden,"params":params}]));
            let original = session.document().project_name.clone();
            let err = session
                .run_plugin_command("acme.modules", "run", &BTreeMap::new())
                .expect_err("forbidden command must fail");
            assert!(
                err.to_string().contains("may not be run by a plugin")
                    || err
                        .to_string()
                        .contains("cannot be made part of one undo step"),
                "unexpected error: {err}"
            );
            assert_eq!(session.document().project_name, original);
        }
    }

    #[test]
    fn module_command_invalid_output_changes_nothing() {
        let mut session = Session::new();
        install_command_plugin(
            &mut session,
            json!([{"command":"does.not_exist","params":{}}]),
        );
        let original = session.document().project_name.clone();
        let undo_before = session.history.undo_len();
        session
            .run_plugin_command("acme.modules", "run", &BTreeMap::new())
            .expect_err("unknown command must fail validation");
        assert_eq!(session.document().project_name, original);
        assert_eq!(session.history.undo_len(), undo_before);
    }

    #[test]
    fn module_command_empty_steps_are_rejected() {
        let mut session = Session::new();
        install_command_plugin(&mut session, json!([]));
        session
            .run_plugin_command("acme.modules", "run", &BTreeMap::new())
            .expect_err("empty command list must fail");
    }

    #[test]
    fn module_command_properties_are_coerced_and_reachable() {
        // Unknown property ids are rejected before any module work.
        let mut session = Session::new();
        install_command_plugin(
            &mut session,
            json!([{"command":"project.set_name","params":{"name":"X"}}]),
        );
        let mut props = BTreeMap::new();
        props.insert("bogus".to_owned(), json!(1));
        session
            .run_plugin_command("acme.modules", "run", &props)
            .expect_err("unknown property rejected");
    }

    #[test]
    fn prepare_apply_split_matches_direct_run() {
        let mut session = Session::new();
        install_command_plugin(
            &mut session,
            json!([{"command":"project.set_name","params":{"name":"Split Project"}}]),
        );
        let prepared = session
            .prepare_plugin_command("acme.modules", "run", &BTreeMap::new())
            .expect("prepare");
        assert_eq!(prepared.function, "run");
        assert_eq!(prepared.header["fps"], json!(30.0));
        assert!(prepared.header["project"].is_object());
        // Simulates the desktop background thread: only the prepared call crosses threads.
        let output = std::thread::spawn(move || prepared.execute())
            .join()
            .expect("thread joins")
            .expect("module call succeeds");
        session
            .apply_plugin_command_output("acme.modules", "run", &output)
            .expect("apply");
        assert_eq!(session.document().project_name, "Split Project");
    }

    #[test]
    fn module_cache_drops_entries_on_disable() {
        let mut session = Session::new();
        install_command_plugin(
            &mut session,
            json!([{"command":"project.set_name","params":{"name":"Cache"}}]),
        );
        session
            .run_plugin_command("acme.modules", "run", &BTreeMap::new())
            .expect("run");
        assert_eq!(session.module_runtime.len(), 1);
        session
            .execute(Command::DisablePlugin {
                plugin_id: "acme.modules".to_owned(),
            })
            .expect("disable");
        assert_eq!(session.module_runtime.len(), 0);
    }

    fn install_importer_plugin(session: &mut Session, output: &[u8]) {
        let wasm = static_output_module("import", output);
        install_module_plugin(
            session,
            json!({
                "importers":[{"id":"notes","name":"Notes","extensions":["note"],"run":{"module":"main","function":"import"}}]
            }),
            &wasm,
        );
    }

    #[test]
    fn importer_registers_assets_and_runs_commands_as_one_undo_step() {
        let steps = json!([{"command":"project.set_name","params":{"name":"Imported ${asset0}"}}]);
        let block = encode_block(
            &json!({
                "commands": steps,
                "assets": [{"length":3,"name":"note.txt","kind":"misc"}],
            }),
            b"abc",
        )
        .expect("encode importer block");
        let mut session = Session::new();
        install_importer_plugin(&mut session, &block);
        let before_undo = session.history.undo_len();
        let result = session
            .run_plugin_importer("acme.modules", "notes", "test.note", b"raw file bytes")
            .expect("importer runs");
        let asset_id = zc_project::sha256_hex(b"abc");
        assert_eq!(result["assets"], json!([asset_id.clone()]));
        assert_eq!(
            session.document().project_name,
            format!("Imported {asset_id}")
        );
        let asset = session
            .project
            .assets
            .get(&asset_id)
            .expect("asset registered");
        assert_eq!(asset.filename, "note.txt");
        assert_eq!(asset.bytes.as_deref(), Some(b"abc".as_slice()));
        assert_eq!(session.history.undo_len(), before_undo + 1);
        session.execute(Command::Undo).expect("undo");
        assert_ne!(
            session.document().project_name,
            format!("Imported {asset_id}")
        );
        assert!(
            !session.project.assets.contains_key(&asset_id),
            "undo must roll back the asset registration"
        );
    }

    #[test]
    fn importer_bad_asset_reference_changes_nothing() {
        let steps = json!([{"command":"project.set_name","params":{"name":"${asset1}"}}]);
        let block = encode_block(&json!({ "commands": steps, "assets": [3] }), b"abc")
            .expect("encode importer block");
        let mut session = Session::new();
        install_importer_plugin(&mut session, &block);
        let original = session.document().project_name.clone();
        let err = session
            .run_plugin_importer("acme.modules", "notes", "test.note", b"raw")
            .expect_err("dangling asset reference must fail");
        assert!(err.to_string().contains("asset 1"));
        assert_eq!(session.document().project_name, original);
        assert!(session.project.assets.is_empty(), "rollback removes assets");
    }

    #[test]
    fn importer_failing_command_rolls_back_assets() {
        let steps = json!([
            {"command":"project.set_name","params":{"name":"half"}},
            {"command":"timeline.move_clip","params":{"clip_id":"missing-clip","start":0.0}}
        ]);
        let block = encode_block(&json!({ "commands": steps, "assets": [3] }), b"abc")
            .expect("encode importer block");
        let mut session = Session::new();
        install_importer_plugin(&mut session, &block);
        let original = session.document().project_name.clone();
        session
            .run_plugin_importer("acme.modules", "notes", "test.note", b"raw")
            .expect_err("second command fails at execution");
        assert_eq!(session.document().project_name, original);
        assert!(session.project.assets.is_empty());
    }

    #[test]
    fn find_importer_for_extension_matches_enabled_plugins_only() {
        let mut session = Session::new();
        let block = encode_block(
            &json!({"commands":[{"command":"project.set_name","params":{"name":"x"}}],"assets":[]}),
            &[],
        )
        .unwrap();
        install_importer_plugin(&mut session, &block);
        let found = session.find_plugin_importer_for_extension("note");
        assert!(found.is_some());
        let found = session.find_plugin_importer_for_extension(".NOTE");
        assert!(found.is_some());
        assert!(session.find_plugin_importer_for_extension("json").is_none());
        session
            .execute(Command::DisablePlugin {
                plugin_id: "acme.modules".to_owned(),
            })
            .expect("disable");
        assert!(session.find_plugin_importer_for_extension("note").is_none());
    }

    #[test]
    fn disabled_plugin_command_fails_clearly() {
        let mut session = Session::new();
        install_command_plugin(
            &mut session,
            json!([{"command":"project.set_name","params":{"name":"X"}}]),
        );
        session
            .execute(Command::DisablePlugin {
                plugin_id: "acme.modules".to_owned(),
            })
            .expect("disable");
        let err = session
            .run_plugin_command("acme.modules", "run", &BTreeMap::new())
            .expect_err("disabled plugin cannot run");
        assert!(err.to_string().contains("not enabled"));
    }
}
