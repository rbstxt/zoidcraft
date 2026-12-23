use super::*;

/// Evaluates the clip-local temporal environment for a frame offset, including
/// the source clip's time curve. Shared by temporal inputs and Shader+ feedback.
pub(super) fn temporal_sample_env<'a>(
    tctx: &TemporalEffectContext<'_>,
    env: &EvalEnv<'a>,
    frame_offset: f64,
) -> EvalEnv<'a> {
    let fps = env.fps.max(1.0);
    let sample_frame = env.frame + frame_offset;
    let sample_abs_frame = env.abs_frame + frame_offset;
    // P7 P0-8: Re-evaluate the clip's `time_curve` at `sample_frame` instead of
    // assuming linear `env.time + frame_offset / fps`!
    let sample_time = if let Some(tc) = tctx.time_curve {
        clip_time_across_cut(tc, sample_frame, env.cut).unwrap_or_else(|| {
            let raw_t = eval_clip_time_curve_raw(tc, sample_frame, fps, env.cut);
            let time_env = EvalEnv {
                frame: sample_frame,
                abs_frame: sample_abs_frame,
                time: raw_t,
                fps,
                ..env.clone()
            };
            eval_clip_time_with_env(tc, &time_env)
        })
    } else {
        env.time + frame_offset / fps
    };
    EvalEnv {
        frame: sample_frame,
        abs_frame: sample_abs_frame,
        time: sample_time,
        fps,
        ..env.clone()
    }
}

impl ProjectRenderEngine {
    // -----------------------------------------------------------------------
    // Effect Stack Execution (Standard 44 + Plugin 12 + CustomShader + Groups)
    // -----------------------------------------------------------------------

    pub(super) fn apply_project_effect_stack_depth(
        &mut self,
        mut source: RenderTarget,
        effects: &[EffectInstance],
        env: &EvalEnv<'_>,
        group_depth: usize,
        mut temporal_ctx: Option<&mut TemporalEffectContext<'_>>,
    ) -> Result<RenderTarget, RenderError> {
        for (idx, fx) in effects.iter().enumerate() {
            if env.sequence.bypassed_effects.contains(&fx.id) {
                continue;
            }
            let fx_env = env.with_effect(fx.id);
            if !eval_bool(&fx.enabled, &fx_env, true) {
                continue;
            }
            if let Some(tctx) = temporal_ctx.as_deref_mut() {
                let mut step_ctx = TemporalEffectContext {
                    backdrop: tctx.backdrop,
                    layer: tctx.layer,
                    track_idx: tctx.track_idx,
                    track_is_3d: tctx.track_is_3d,
                    transparent_background: tctx.transparent_background,
                    shared_camera: tctx.shared_camera,
                    time_curve: tctx.time_curve,
                    prefix_effects: if group_depth == 0 {
                        &effects[..idx]
                    } else {
                        tctx.prefix_effects
                    },
                    visited_comps: tctx.visited_comps,
                    visited_tracks: tctx.visited_tracks,
                    comp_depth: tctx.comp_depth,
                    depth: tctx.depth,
                    scene_override: tctx.scene_override,
                };
                source = self.apply_single_effect(
                    source,
                    fx,
                    &fx_env,
                    group_depth,
                    Some(&mut step_ctx),
                )?;
            } else {
                source = self.apply_single_effect(source, fx, &fx_env, group_depth, None)?;
            }
        }
        Ok(source)
    }

    pub(super) fn apply_single_effect(
        &mut self,
        source: RenderTarget,
        fx: &EffectInstance,
        env: &EvalEnv<'_>,
        group_depth: usize,
        temporal_ctx: Option<&mut TemporalEffectContext<'_>>,
    ) -> Result<RenderTarget, RenderError> {
        match &fx.kind {
            EffectKind::EffectGroup {
                custom_properties,
                children,
            } => {
                if group_depth >= MAX_EFFECT_GROUP_DEPTH {
                    warn!(
                        depth = group_depth,
                        "skipping EffectGroup exceeding max nesting depth"
                    );
                    return Ok(source);
                }
                let mut group_props = env.parent_props.clone();
                for cp in custom_properties {
                    let val = eval_property_track(&cp.track, env);
                    group_props.insert(cp.name.clone(), property_value_to_expr(&val));
                }
                let child_env = env.with_parent_props(&group_props);
                self.apply_project_effect_stack_depth(
                    source,
                    children,
                    &child_env,
                    group_depth + 1,
                    temporal_ctx,
                )
            }
            EffectKind::Standard(effect_id) => self.apply_builtin_effect(
                source,
                effect_id,
                &fx.params,
                &fx.preserved,
                env,
                temporal_ctx,
            ),
            EffectKind::Plugin {
                plugin_id,
                effect_id,
            } => {
                // Node effects compile to standalone GLSL and must continue rendering even
                // when the optional `node-effect` editor plugin toggle is disabled.
                let is_node_effect = matches!(
                    effect_id.to_ascii_lowercase().as_str(),
                    "nodeeffect" | "node-effect"
                ) || plugin_id.eq_ignore_ascii_case("node-effect");
                if !is_node_effect && !env.plugins.is_enabled(plugin_id) {
                    return Ok(source);
                }
                // Handle temporal, node-effect, layer-input, and all native/plugin GPU effects.
                if matches!(
                    effect_id.as_str(),
                    "timeoffset"
                        | "posterizetime"
                        | "posterizetime-legacy"
                        | "timeremap"
                        | "time-remap"
                        | "layer-input"
                        | "layerinput"
                        | "layer-input-displacement"
                        | "layerinputdisplacement"
                        | "nodeeffect"
                        | "node-effect"
                ) || lookup_effect_shader(effect_id).is_some()
                {
                    self.apply_builtin_effect(
                        source,
                        effect_id,
                        &fx.params,
                        &fx.preserved,
                        env,
                        temporal_ctx,
                    )
                } else {
                    debug!(
                        plugin_id,
                        effect_id, "plugin effect has no standalone GPU pass; bypassing"
                    );
                    Ok(source)
                }
            }
            EffectKind::CustomShader {
                frag_shader,
                custom_properties,
            } => self.apply_custom_glsl_shader(
                source,
                frag_shader,
                custom_properties,
                env,
                temporal_ctx,
                Some(&fx.enabled),
            ),
        }
    }

    pub(super) fn render_temporal_layer_sample(
        &mut self,
        tctx: &mut TemporalEffectContext<'_>,
        env: &EvalEnv<'_>,
        frame_offset: f64,
        width: u32,
        height: u32,
    ) -> Result<Option<RenderTarget>, RenderError> {
        if tctx.depth >= MAX_TEMPORAL_DEPTH {
            return Ok(None);
        }
        let sample_env = temporal_sample_env(tctx, env, frame_offset);

        // Wave 2D A1: For Adjustment layers, re-render lower visible tracks (`tracks[0..track_idx]`)
        // at `sample_abs_frame` into a fresh temporary `RenderTarget` instead of reusing frozen `tctx.backdrop`!
        let fresh_adj_backdrop = if matches!(tctx.layer.kind, LayerKind::Adjustment)
            && let Some(track_idx) = tctx.track_idx
        {
            Some(self.render_sequence_prefix_tracks(
                env.project,
                env.sequence,
                env.plugins,
                sample_env.abs_frame,
                track_idx,
                width,
                height,
                tctx.visited_comps,
                tctx.visited_tracks,
                tctx.comp_depth,
                tctx.depth + 1,
                tctx.transparent_background,
            )?)
        } else {
            None
        };

        let effective_backdrop = fresh_adj_backdrop.as_ref().unwrap_or(tctx.backdrop);
        let rendered = self.render_layer_content(
            effective_backdrop,
            tctx.layer,
            &sample_env,
            width,
            height,
            tctx.visited_comps,
            tctx.visited_tracks,
            tctx.comp_depth,
            if tctx.track_is_3d {
                tctx.shared_camera
            } else {
                None
            },
            tctx.scene_override,
        );
        let Some(mut target) = (match rendered {
            Ok(opt) => opt,
            Err(err) => {
                if let Some(bd) = fresh_adj_backdrop {
                    self.targets.release(bd);
                }
                return Err(err);
            }
        }) else {
            if let Some(bd) = fresh_adj_backdrop {
                self.targets.release(bd);
            }
            return Ok(None);
        };

        // Wave 2D A1: Pass a child `TemporalEffectContext` with `depth + 1` into prefix effects
        // so stacked temporal effects (e.g. `echo` after `timeoffset` or `timeremap`) work!
        if !tctx.prefix_effects.is_empty() {
            let fx_res = if tctx.depth + 1 < MAX_TEMPORAL_DEPTH {
                let mut child_tctx = TemporalEffectContext {
                    backdrop: effective_backdrop,
                    layer: tctx.layer,
                    track_idx: tctx.track_idx,
                    track_is_3d: tctx.track_is_3d,
                    transparent_background: tctx.transparent_background,
                    shared_camera: tctx.shared_camera,
                    time_curve: tctx.time_curve,
                    prefix_effects: &[],
                    visited_comps: tctx.visited_comps,
                    visited_tracks: tctx.visited_tracks,
                    comp_depth: tctx.comp_depth,
                    depth: tctx.depth + 1,
                    scene_override: tctx.scene_override,
                };
                self.apply_project_effect_stack_depth(
                    target,
                    tctx.prefix_effects,
                    &sample_env,
                    0,
                    Some(&mut child_tctx),
                )
            } else {
                self.apply_project_effect_stack_depth(
                    target,
                    tctx.prefix_effects,
                    &sample_env,
                    0,
                    None,
                )
            };
            if let Some(bd) = fresh_adj_backdrop {
                self.targets.release(bd);
            }
            target = fx_res?;
        } else if let Some(bd) = fresh_adj_backdrop {
            self.targets.release(bd);
        }
        Ok(Some(target))
    }
}
