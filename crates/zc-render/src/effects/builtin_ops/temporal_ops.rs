use super::*;

impl EffectRegistry {
    pub(crate) fn upload_param_lut(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        effect_id: &str,
        params: &EffectParams,
    ) -> Option<wgpu::Texture> {
        let key = match effect_id {
            "gradientoverlay" => "gradient",
            "cubelut" | "colorcurves" => "lut",
            _ => return None,
        };
        let max_dim = device.limits().max_texture_dimension_2d;
        match params.values.get(key) {
            Some(EffectParamValue::Lut1D(entries)) if !entries.is_empty() => {
                let width = u32::try_from(entries.len()).ok()?;
                if width > max_dim {
                    return None;
                }
                let raw_bytes = entries.len().checked_mul(4)?;
                let mut raw = Vec::with_capacity(raw_bytes);
                for px in entries {
                    raw.extend_from_slice(px);
                }
                Some(upload_rgba8_texture(
                    device,
                    queue,
                    "zc-effect-lut-1d",
                    width,
                    1,
                    &raw,
                ))
            }
            Some(EffectParamValue::Lut3D { size, data }) if *size >= 2 => {
                let n = *size;
                let width = n.checked_mul(n)?;
                let height = n;
                if width > max_dim || height > max_dim {
                    return None;
                }
                let expected = (width as usize)
                    .checked_mul(height as usize)?
                    .checked_mul(4)?;
                if data.len() < expected {
                    return None;
                }
                Some(upload_rgba8_texture(
                    device,
                    queue,
                    "zc-effect-lut-3d-unwrapped",
                    width,
                    height,
                    &data[..expected],
                ))
            }
            _ => {
                if effect_id == "colorcurves"
                    && let Some(curves_json) = params.string("curves")
                {
                    let lut_bytes = bake_curves_json_rgba8(curves_json);
                    return Some(upload_rgba8_texture(
                        device,
                        queue,
                        "zc-effect-colorcurves-lut",
                        256,
                        1,
                        &lut_bytes,
                    ));
                }
                None
            }
        }
    }

    /// Wave 2D helper: blends two temporal frames (`input` = frame A, `aux` = frame B)
    /// using linear premul (`mode = 0`), straight (`mode = 1`), or optical-flow warp (`mode = 2`).
    #[allow(clippy::too_many_arguments)]
    pub fn run_frame_mix(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame_a: &wgpu::TextureView,
        frame_b: &wgpu::TextureView,
        output: &wgpu::TextureView,
        resolution: [f32; 2],
        frac: f32,
        blend_mode: u32,
    ) -> Result<(), EffectError> {
        let canonical = self.ensure_pipeline(device, "framemix", false)?;
        let params = EffectParams::new(resolution, 0.0, 0.0);
        let mut u = EffectUniforms::from_params(&params);
        u.mode = blend_mode.min(2);
        u.flags = 1;
        u.p0 = [frac.clamp(0.0, 1.0), 0.0, 0.0, 0.0];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u,
            frame_a,
            output,
            Some(frame_b),
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        Ok(())
    }

    /// Wave 2D helper: accumulates one weighted shutter sample (`sample_view`) into `acc_in -> acc_out`.
    #[allow(clippy::too_many_arguments)]
    pub fn run_shutter_accumulate(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        acc_in: &wgpu::TextureView,
        sample_view: &wgpu::TextureView,
        acc_out: &wgpu::TextureView,
        resolution: [f32; 2],
        weight: f32,
        inv_total_weight: f32,
        init: bool,
        finalize: bool,
        target_format: wgpu::TextureFormat,
    ) -> Result<(), EffectError> {
        let canonical =
            self.ensure_pipeline_for_format(device, "shutteraccum", false, target_format)?;
        let params = EffectParams::new(resolution, 0.0, 0.0);
        let mut u = EffectUniforms::from_params(&params);
        u.flags = 1u32 | (u32::from(init) << 1) | (u32::from(finalize) << 2);
        u.p0 = [weight.max(0.0), inv_total_weight.max(0.0), 0.0, 0.0];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, target_format),
            &u,
            acc_in,
            acc_out,
            Some(sample_view),
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        Ok(())
    }

    /// Wave 2D helper: composites one temporal slice (`slice_view`) into `acc_in -> acc_out`
    /// for `timedisplacement` guided by optional `map_view`.
    #[allow(clippy::too_many_arguments)]
    pub fn run_time_displacement_slice(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        acc_in: &wgpu::TextureView,
        slice_view: &wgpu::TextureView,
        map_view: Option<&wgpu::TextureView>,
        acc_out: &wgpu::TextureView,
        params: &EffectParams,
        slice_index: u32,
        num_slices: u32,
    ) -> Result<(), EffectError> {
        let canonical = self.ensure_pipeline(device, "timedisplacement", false)?;
        let mut u = pack_effect_uniforms("timedisplacement", params, true, map_view.is_some());
        u.mode = 0;
        u.flags = 1u32 | (u32::from(map_view.is_some()) << 1);
        u.p0[0] = slice_index as f32;
        u.p0[1] = num_slices.max(2) as f32;
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u,
            acc_in,
            acc_out,
            Some(slice_view),
            map_view,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        Ok(())
    }

    /// Wave 2D helper: folds one temporal tap (`tap_view`) into `acc_in -> acc_out` for `ccwidetime`.
    #[allow(clippy::too_many_arguments)]
    pub fn run_wide_time_tap(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        acc_in: &wgpu::TextureView,
        tap_view: &wgpu::TextureView,
        acc_out: &wgpu::TextureView,
        params: &EffectParams,
        weight: f32,
        init: bool,
        native_motion_blur: bool,
    ) -> Result<(), EffectError> {
        let canonical = self.ensure_pipeline(device, "ccwidetime", false)?;
        let mut u = pack_effect_uniforms("ccwidetime", params, true, false);
        u.flags = 1u32 | (u32::from(init) << 1) | (u32::from(native_motion_blur) << 2);
        u.p0[0] = weight.max(0.0);
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u,
            acc_in,
            acc_out,
            Some(tap_view),
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        Ok(())
    }
}
