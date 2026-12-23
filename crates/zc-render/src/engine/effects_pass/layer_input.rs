use super::*;

impl ProjectRenderEngine {
    pub(super) fn apply_layer_input_effect(
        &mut self,
        source: RenderTarget,
        reg_params: &RegEffectParams,
        source_image_asset: &Option<String>,
        aux_tex: &Option<Arc<RenderTarget>>,
        env: &EvalEnv<'_>,
        mut temporal_ctx: Option<&mut TemporalEffectContext<'_>>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        let track_ref = match reg_params
            .values
            .get("source")
            .or_else(|| reg_params.values.get("layer"))
        {
            Some(RegParamValue::String(s)) => s.clone(),
            _ => String::new(),
        };
        let stage = match reg_params.values.get("stage") {
            Some(RegParamValue::String(s)) => s.as_str(),
            _ => "effects-masks",
        };
        let opacity = reg_params.float_or("opacity", 1.0).clamp(0.0, 1.0);
        let blend = match reg_params.values.get("blending") {
            Some(RegParamValue::String(tok)) => {
                BlendMode::from_token(tok).unwrap_or(BlendMode::SrcOver)
            }
            _ => BlendMode::SrcOver,
        };

        if track_ref.eq_ignore_ascii_case("image")
            || (track_ref.is_empty() && source_image_asset.is_some())
        {
            let img_tex = source_image_asset
                .as_deref()
                .and_then(|id| self.ensure_image_asset_texture(env.project, id, true))
                .or_else(|| aux_tex.clone());
            if let Some(img) = img_tex {
                let dst = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                )?;
                self.compositor.composite_layer(
                    &self.ctx,
                    &source,
                    &img,
                    &dst,
                    LayerTransform2D::default(),
                    opacity,
                    blend,
                );
                self.targets.release(source);
                return Ok(dst);
            }
            return Ok(source);
        }
        if let Some(tctx) = temporal_ctx
            && let Some(captured) = self.render_track_source(
                &track_ref,
                stage,
                env,
                width,
                height,
                tctx.visited_comps,
                tctx.visited_tracks,
                tctx.comp_depth,
            )?
        {
            let dst =
                self.targets
                    .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
            self.compositor.composite_layer(
                &self.ctx,
                &source,
                &captured,
                &dst,
                LayerTransform2D::default(),
                opacity,
                blend,
            );
            self.targets.release(captured);
            self.targets.release(source);
            return Ok(dst);
        }
        Ok(source)
    }

    pub(super) fn apply_layer_input_displacement_effect(
        &mut self,
        source: RenderTarget,
        reg_params: &RegEffectParams,
        source_image_asset: &Option<String>,
        aux_tex: &Option<Arc<RenderTarget>>,
        env: &EvalEnv<'_>,
        mut temporal_ctx: Option<&mut TemporalEffectContext<'_>>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        let track_ref = match reg_params
            .values
            .get("source")
            .or_else(|| reg_params.values.get("layer"))
        {
            Some(RegParamValue::String(s)) => s.clone(),
            _ => String::new(),
        };
        let stage = match reg_params.values.get("stage") {
            Some(RegParamValue::String(s)) => s.as_str(),
            _ => "effects-masks",
        };
        let mut owned_disp_target: Option<RenderTarget> = None;
        let mut shared_disp_tex: Option<Arc<RenderTarget>> = None;
        if track_ref.eq_ignore_ascii_case("image")
            || (track_ref.is_empty() && source_image_asset.is_some())
        {
            shared_disp_tex = source_image_asset
                .as_deref()
                .and_then(|id| self.ensure_image_asset_texture(env.project, id, false))
                .or_else(|| aux_tex.clone());
        } else if !track_ref.is_empty()
            && let Some(tctx) = temporal_ctx
        {
            owned_disp_target = self.render_track_source(
                &track_ref,
                stage,
                env,
                width,
                height,
                tctx.visited_comps,
                tctx.visited_tracks,
                tctx.comp_depth,
            )?;
        } else {
            shared_disp_tex = aux_tex.clone();
        }
        let dst =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        let mut encoder = self.ctx.encoder();
        let aux_view = owned_disp_target
            .as_ref()
            .map(|t| &t.view)
            .or_else(|| shared_disp_tex.as_deref().map(|t| &t.view));
        let targets = EffectTargets {
            input: &source.view,
            output: &dst.view,
            aux: aux_view,
            aux2: None,
        };
        let run_res = self.effects.run_effect(
            &self.ctx.device,
            &self.ctx.queue,
            &mut encoder,
            "layerinputdisplacement",
            reg_params,
            &targets,
        );
        if let Some(ot) = owned_disp_target {
            self.targets.release(ot);
        }
        match run_res {
            Ok(true) => {
                drop(encoder);
                self.targets.release(source);
                Ok(dst)
            }
            Ok(false) => {
                self.targets.release(dst);
                Ok(source)
            }
            Err(err) => {
                self.targets.release(dst);
                self.targets.release(source);
                Err(RenderError::Effect(err.to_string()))
            }
        }
    }
}
