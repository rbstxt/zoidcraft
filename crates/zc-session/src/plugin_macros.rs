//! API-1 macro command validation and transactional execution.
//!
//! Macros are ordinary editor commands in the same JSON shape accepted by
//! `zoidcraft-cli control`. Every step is parsed and validated before the first
//! mutation. Execution is wrapped in one session transaction, so the whole macro is
//! either applied as exactly one undo step or rolled back with no project change.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use zc_plugin::ContributionRun;

use crate::Session;
use crate::commands::Command;
use crate::document::SessionError;
use crate::plugin_modules::{
    coerce_plugin_properties, command_step_name_and_params, validate_plugin_command,
};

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

        let properties = coerce_plugin_properties(input_properties, property_schemas)?;
        let selection: Vec<String> = self.selection.clip_ids.to_vec();

        let mut commands = Vec::with_capacity(arr.len());
        for (index, raw_step) in arr.iter().enumerate() {
            let substituted = substitute_json(raw_step, &properties, &selection, 0)?;
            let (name, params) = command_step_name_and_params(&substituted, index)?;
            commands.push(validate_plugin_command(&name, params, index)?);
        }
        Ok(commands)
    }

    /// Runs an enabled API-1 plugin command atomically: macros through step substitution,
    /// module-backed commands through the sandboxed module runtime. Both validate every step
    /// before the first mutation and apply exactly one undo step.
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
        let is_module = plugin
            .manifest
            .contributes
            .commands
            .iter()
            .find(|c| c.id == command_id)
            .map(|c| matches!(c.run, ContributionRun::Module(_)));
        let Some(is_module) = is_module else {
            return Err(SessionError::NotFound(format!(
                "plugin command '{plugin_id}/{command_id}'"
            )));
        };
        if is_module {
            return self.run_module_plugin_command(plugin_id, command_id, input_properties);
        }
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
        let steps = plugin.macro_steps.get(&command.id).ok_or_else(|| {
            SessionError::Plugin(format!(
                "macro steps for '{plugin_id}/{command_id}' are missing"
            ))
        })?;
        let commands =
            self.validate_plugin_macro_steps(steps, input_properties, &command.properties)?;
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

    fn install_macro_plugin(session: &mut Session) {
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
            (
                "steps.json".to_owned(),
                Arc::from(
                    br#"[{"command":"project.set_name","params":{"name":"${name}"}}]"#.as_slice(),
                ),
            ),
        ]);
        let hooks = PluginValidationHooks::new(&|_| Ok(()));
        let prepared = parse_api_plugin_files(files, &hooks).expect("parse plugin");
        session
            .plugins
            .install_api_plugin(prepared.plugin, true)
            .expect("install plugin");
        let _ = session.plugins.enable("acme.macro");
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
        assert!(err.to_string().contains("unknown plugin command property"));
        assert_eq!(session.document().project_name, original);
    }
}
