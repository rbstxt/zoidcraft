use super::*;

impl ProjectRenderEngine {
    pub(super) fn apply_node_effect(
        &mut self,
        source: RenderTarget,
        param_tracks: &BTreeMap<String, PropertyTrack>,
        preserved: &BTreeMap<String, serde_json::Value>,
        env: &EvalEnv<'_>,
        temporal_ctx: Option<&mut TemporalEffectContext<'_>>,
    ) -> Result<RenderTarget, RenderError> {
        let graph_json: Option<serde_json::Value> = param_tracks
            .get("graph")
            .map(|t| eval_property_track(t, env))
            .and_then(|pv| match pv {
                PropertyValue::Json(v) => Some(v),
                PropertyValue::Text(s) | PropertyValue::Shader(s) | PropertyValue::List(s) => {
                    serde_json::from_str(&s).ok()
                }
                _ => None,
            })
            .or_else(|| {
                preserved.get("graph").and_then(|v| match v {
                    serde_json::Value::String(s) => serde_json::from_str(s).ok(),
                    other => Some(other.clone()),
                })
            });
        let Some(graph) = graph_json else {
            return Ok(source);
        };
        let compiled = match self.get_or_compile_node_effect(&graph) {
            Ok(c) => c,
            Err(err) => {
                warn!(error = %err, "failed to compile nodeeffect graph");
                return Ok(source);
            }
        };
        let mut node_props: Vec<CustomProperty> = Vec::with_capacity(compiled.parameters.len() + 1);
        if compiled.uses_time {
            node_props.push(CustomProperty {
                name: "ne_time".to_owned(),
                prop_type: None,
                track: PropertyTrack::number(env.time),
                metadata: BTreeMap::new(),
            });
        }
        for param in &compiled.parameters {
            let default_track = match param.kind {
                1 => PropertyTrack::vec3([
                    f64::from(*param.default_value.first().unwrap_or(&0.0)),
                    f64::from(*param.default_value.get(1).unwrap_or(&0.0)),
                    f64::from(*param.default_value.get(2).unwrap_or(&0.0)),
                ]),
                2 => PropertyTrack::vec2([
                    f64::from(*param.default_value.first().unwrap_or(&0.0)),
                    f64::from(*param.default_value.get(1).unwrap_or(&0.0)),
                ]),
                _ => PropertyTrack::number(f64::from(*param.default_value.first().unwrap_or(&0.0))),
            };
            let track = param_tracks
                .get(&param.uniform_name)
                .or_else(|| param_tracks.get(&param.id))
                .or_else(|| param_tracks.get(&param.label))
                .cloned()
                .unwrap_or(default_track);
            node_props.push(CustomProperty {
                name: param.uniform_name.clone(),
                prop_type: None,
                track,
                metadata: BTreeMap::new(),
            });
        }
        return self.apply_custom_glsl_shader(
            source,
            &compiled.glsl_source,
            &node_props,
            env,
            temporal_ctx,
            None,
        );
    }
}
