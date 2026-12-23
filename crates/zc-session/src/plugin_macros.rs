//! API-1 macro command validation and transactional execution.
//!
//! Macros are ordinary editor commands in the same JSON shape accepted by
//! `zoidcraft-cli control`. Every step is parsed and validated before the first
//! mutation. Execution is wrapped in one session transaction, so the whole macro is
//! either applied as exactly one undo step or rolled back with no project change.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use zc_plugin::ContributionRun;

use crate::Session;
use crate::commands::Command;
use crate::document::SessionError;

const MAX_MACRO_STEPS: usize = 128;
const MAX_MACRO_DEPTH_JSON: usize = 64;

fn scalar_to_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => serde_json::to_string(other).unwrap_or_else(|_| "null".to_owned()),
    }
}

fn substitute_string(
    raw: &str,
    properties: &BTreeMap<String, Value>,
    selection: &[String],
) -> Result<Value, SessionError> {
    let mut cursor = 0usize;
    let mut out = String::new();
    let mut exact: Option<Value> = None;
    let mut substitutions = 0usize;
    while let Some(rel_start) = raw[cursor..].find("${") {
        let start = cursor + rel_start;
        let Some(rel_end) = raw[start + 2..].find('}') else {
            return Err(SessionError::InvalidArgument(format!(
                "unterminated macro placeholder in '{raw}'"
            )));
        };
        let end = start + 2 + rel_end;
        let name = &raw[start + 2..end];
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(SessionError::InvalidArgument(format!(
                "invalid macro placeholder '${{{name}}}'"
            )));
        }
        let replacement = if name == "selection" {
            Value::Array(selection.iter().cloned().map(Value::String).collect())
        } else {
            properties.get(name).cloned().ok_or_else(|| {
                SessionError::InvalidArgument(format!(
                    "macro references unknown property '${{{name}}}'"
                ))
            })?
        };
        substitutions += 1;
        if start == 0 && end + 1 == raw.len() {
            exact = Some(replacement);
        } else {
            let text = if name == "selection" {
                selection.join(",")
            } else {
                scalar_to_string(&replacement)
            };
            out.push_str(&raw[cursor..start]);
            out.push_str(&text);
        }
        cursor = end + 1;
    }
    if substitutions == 0 {
        return Ok(Value::String(raw.to_owned()));
    }
    if let Some(exact) = exact {
        return Ok(exact);
    }
    out.push_str(&raw[cursor..]);
    Ok(Value::String(out))
}

fn substitute_json(
    value: &Value,
    properties: &BTreeMap<String, Value>,
    selection: &[String],
    depth: usize,
) -> Result<Value, SessionError> {
    if depth > MAX_MACRO_DEPTH_JSON {
        return Err(SessionError::InvalidArgument(
            "macro parameter JSON nesting exceeds limit".to_owned(),
        ));
    }
    match value {
        Value::String(s) => substitute_string(s, properties, selection),
        Value::Array(items) => items
            .iter()
            .map(|v| substitute_json(v, properties, selection, depth + 1))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (key, item) in map {
                out.insert(
                    key.clone(),
                    substitute_json(item, properties, selection, depth + 1)?,
                );
            }
            Ok(Value::Object(out))
        }
        other => Ok(other.clone()),
    }
}

fn validate_macro_step_shape(step: &Value, index: usize) -> Result<(String, Value), SessionError> {
    let obj = step.as_object().ok_or_else(|| {
        SessionError::InvalidArgument(format!("macro step {index} must be an object"))
    })?;
    for key in obj.keys() {
        if key != "command" && key != "params" {
            return Err(SessionError::InvalidArgument(format!(
                "macro step {index} has unknown key '{key}'"
            )));
        }
    }
    let command = obj
        .get("command")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            SessionError::InvalidArgument(format!(
                "macro step {index}.command must be a non-empty string"
            ))
        })?
        .to_owned();
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));
    if !params.is_object() && !params.is_null() {
        return Err(SessionError::InvalidArgument(format!(
            "macro step {index}.params must be an object"
        )));
    }
    Ok((command, params))
}

impl Session {
    /// Validates macro steps without mutating the session. Returns the typed commands after
    /// placeholder substitution and command-schema validation.
    pub fn validate_plugin_macro_steps(
        &self,
        steps: &Value,
        input_properties: &BTreeMap<String, Value>,
        property_schemas: &[zc_plugin::PluginPropertySchema],
    ) -> Result<Vec<Command>, SessionError> {
        let arr = steps.as_array().ok_or_else(|| {
            SessionError::InvalidArgument("macro steps must be a JSON array".to_owned())
        })?;
        if arr.is_empty() || arr.len() > MAX_MACRO_STEPS {
            return Err(SessionError::InvalidArgument(format!(
                "macro must contain 1..{MAX_MACRO_STEPS} steps"
            )));
        }

        let schema_ids: BTreeSet<&str> = property_schemas.iter().map(|p| p.id.as_str()).collect();
        for key in input_properties.keys() {
            if !schema_ids.contains(key.as_str()) {
                return Err(SessionError::InvalidArgument(format!(
                    "unknown macro property '{key}'"
                )));
            }
        }
        let mut properties = BTreeMap::new();
        for schema in property_schemas {
            let authored = input_properties.get(&schema.id).unwrap_or(&schema.default);
            properties.insert(schema.id.clone(), schema.coerce_value(authored));
        }
        let selection: Vec<String> = self.selection.clip_ids.to_vec();

        let mut commands = Vec::with_capacity(arr.len());
        for (index, raw_step) in arr.iter().enumerate() {
            let substituted = substitute_json(raw_step, &properties, &selection, 0)?;
            let (name, params) = validate_macro_step_shape(&substituted, index)?;
            let command = Command::from_name_and_params(&name, params).map_err(|e| {
                SessionError::InvalidArgument(format!("macro step {index} is invalid: {e}"))
            })?;
            if !command.is_undoable() {
                return Err(SessionError::InvalidOperation(format!(
                    "macro step {index} command '{}' cannot be made part of one undo step",
                    command.id()
                )));
            }
            commands.push(command);
        }
        Ok(commands)
    }

    /// Runs an enabled API-1 plugin macro command atomically. Module-backed commands are
    /// recognized but fail clearly until `zc-plugin-host` is wired into the application.
    pub fn run_plugin_command(
        &mut self,
        plugin_id: &str,
        command_id: &str,
        input_properties: &BTreeMap<String, Value>,
    ) -> Result<Value, SessionError> {
        if !self.plugins.is_enabled(plugin_id) {
            return Err(SessionError::Plugin(format!(
                "plugin '{plugin_id}' is not enabled"
            )));
        }
        let Some(plugin) = self.plugins.api_plugin(plugin_id) else {
            return Err(SessionError::Plugin(format!(
                "plugin '{plugin_id}' is not loaded; wait for plugin lazy loading and try again"
            )));
        };
        let Some(command) = plugin
            .manifest
            .contributes
            .commands
            .iter()
            .find(|c| c.id == command_id)
        else {
            return Err(SessionError::NotFound(format!(
                "plugin command '{plugin_id}/{command_id}'"
            )));
        };
        let steps = match &command.run {
            ContributionRun::Module(call) => {
                return Err(SessionError::InvalidOperation(format!(
                    "plugin command '{plugin_id}/{command_id}' needs the module runtime (module '{}', function '{}')",
                    call.module, call.function
                )));
            }
            ContributionRun::Macro { .. } => {
                plugin.macro_steps.get(&command.id).ok_or_else(|| {
                    SessionError::Plugin(format!(
                        "macro steps for '{plugin_id}/{command_id}' are missing"
                    ))
                })?
            }
        };
        let commands =
            self.validate_plugin_macro_steps(steps, input_properties, &command.properties)?;
        if self.history.is_in_transaction() {
            return Err(SessionError::InvalidOperation(
                "cannot run a plugin macro inside an open transaction".to_owned(),
            ));
        }
        let label = format!("plugin command {plugin_id}/{command_id}");
        self.begin_transaction(label.clone())?;
        let mut results = Vec::with_capacity(commands.len());
        for command in commands {
            match self.execute(command) {
                Ok(value) => results.push(value),
                Err(err) => {
                    let _ = self.cancel_transaction();
                    return Err(SessionError::InvalidOperation(format!(
                        "plugin command '{plugin_id}/{command_id}' failed and was rolled back: {err}"
                    )));
                }
            }
        }
        let committed = self.commit_transaction(true)?;
        Ok(json!({
            "plugin": plugin_id,
            "command": command_id,
            "steps": results.len(),
            "undo_step": committed,
            "results": results,
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use serde_json::json;
    use zc_plugin::{PluginValidationHooks, parse_api_plugin_files};

    use super::*;
    use crate::Session;

    const GLSL: &str = "void main(){gl_FragColor=vec4(1.0);}";

    fn install_macro_plugin_steps(session: &mut Session, steps: &'static [u8]) {
        let manifest = json!({
            "format":"zoidcraft-plugin","api":1,"id":"acme.macro","name":"Macro","version":"1.0.0","author":"A",
            "contributes":{
                "effects":[{"id":"fx","name":"FX","shader":"fx.glsl","properties":[]}],
                "commands":[{"id":"rename","name":"Rename","properties":[{"id":"name","name":"Name","type":"text","default":"Macro Project"}],"run":{"steps":"steps.json"}}]
            }
        });
        let files = BTreeMap::from([
            (
                "plugin.json".to_owned(),
                Arc::from(serde_json::to_vec(&manifest).unwrap()),
            ),
            ("fx.glsl".to_owned(), Arc::from(GLSL.as_bytes())),
            ("steps.json".to_owned(), Arc::from(steps)),
        ]);
        let hooks = PluginValidationHooks::new(&|_| Ok(()));
        let prepared = parse_api_plugin_files(files, &hooks).expect("parse plugin");
        session
            .plugins
            .install_api_plugin(prepared.plugin, true)
            .expect("install plugin");
        let _ = session.plugins.enable("acme.macro");
    }

    fn install_macro_plugin(session: &mut Session) {
        install_macro_plugin_steps(
            session,
            br#"[{"command":"project.set_name","params":{"name":"${name}"}}]"#,
        );
    }

    #[test]
    fn macro_runs_as_one_undo_step() {
        let mut session = Session::new();
        install_macro_plugin(&mut session);
        let before_undo = session.history.undo_len();
        let result = session
            .run_plugin_command("acme.macro", "rename", &BTreeMap::new())
            .expect("macro should run");
        assert_eq!(result["steps"], json!(1));
        assert_eq!(session.document().project_name, "Macro Project");
        assert_eq!(session.history.undo_len(), before_undo + 1);
        session.execute(Command::Undo).expect("undo");
        assert_ne!(session.document().project_name, "Macro Project");
    }

    #[test]
    fn plugin_functions_may_call_earlier_ones_but_not_leave_their_body() {
        let function = |name: &str, body: &str| zc_plugin::FunctionContribution {
            name: name.to_owned(),
            params: vec!["t".to_owned()],
            body: body.to_owned(),
        };
        let earlier = [function("half", "t / 2")];
        let check =
            |body: &str| crate::validate_api_plugin_function(&function("next", body), &earlier);
        check("half(t) + 1").unwrap();
        assert!(check("missing(t)").is_err());
        assert!(check("0); } function other(t) { return (0").is_err());
    }

    #[test]
    fn invalid_macro_changes_nothing() {
        let mut session = Session::new();
        install_macro_plugin(&mut session);
        let original = session.document().project_name.clone();
        let mut props = BTreeMap::new();
        props.insert("extra".to_owned(), json!(1));
        let err = session
            .run_plugin_command("acme.macro", "rename", &props)
            .expect_err("unknown property must fail before mutation");
        assert!(err.to_string().contains("unknown macro property"));
        assert_eq!(session.document().project_name, original);
    }
    #[test]
    fn session_execute_wraps_macro_in_exactly_one_history_entry() {
        let mut session = Session::new();
        install_macro_plugin(&mut session);
        let before_undo = session.history.undo_len();
        session
            .execute(Command::RunPluginCommand {
                plugin_id: "acme.macro".to_owned(),
                command_id: "rename".to_owned(),
                properties: BTreeMap::new(),
            })
            .expect("macro through execute should run");
        assert_eq!(session.document().project_name, "Macro Project");
        assert_eq!(
            session.history.undo_len(),
            before_undo + 1,
            "Session::execute must not add a second history entry around the macro transaction"
        );
    }

    #[test]
    fn failed_second_of_three_steps_rolls_back_everything() {
        let mut session = Session::new();
        install_macro_plugin_steps(
            &mut session,
            br#"[
                {"command":"project.set_name","params":{"name":"step one"}},
                {"command":"property.set_value","params":{"target_id":"missing","property":"opacity","value":0.5}},
                {"command":"project.set_name","params":{"name":"step three"}}
            ]"#,
        );
        let original = session.document().project_name.clone();
        let before_undo = session.history.undo_len();
        let err = session
            .execute(Command::RunPluginCommand {
                plugin_id: "acme.macro".to_owned(),
                command_id: "rename".to_owned(),
                properties: BTreeMap::new(),
            })
            .expect_err("step two must fail during execution");
        assert!(err.to_string().contains("rolled back"));
        assert_eq!(session.document().project_name, original);
        assert_eq!(session.history.undo_len(), before_undo);
    }

    #[test]
    fn undo_restores_every_step_of_a_successful_macro() {
        let mut session = Session::new();
        install_macro_plugin_steps(
            &mut session,
            br#"[
                {"command":"project.set_name","params":{"name":"step one"}},
                {"command":"timeline.add_marker","params":{"frame":4.0,"name":"macro marker"}},
                {"command":"project.set_name","params":{"name":"step three"}}
            ]"#,
        );
        let original = session.document().project_name.clone();
        session
            .execute(Command::RunPluginCommand {
                plugin_id: "acme.macro".to_owned(),
                command_id: "rename".to_owned(),
                properties: BTreeMap::new(),
            })
            .expect("macro should run");
        assert_eq!(session.document().project_name, "step three");
        assert!(
            session
                .active_sequence()
                .markers
                .iter()
                .any(|marker| marker.label == "macro marker")
        );
        session.execute(Command::Undo).expect("undo macro");
        assert_eq!(session.document().project_name, original);
        assert!(
            !session
                .active_sequence()
                .markers
                .iter()
                .any(|marker| marker.label == "macro marker")
        );
    }
}
