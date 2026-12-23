use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrackMatteMode {
    Alpha = 1,
    AlphaInverted = 2,
    Luma = 3,
    LumaInverted = 4,
}

pub(crate) const TRACK_MATTE_FRAGMENT_WGSL: &str = r#"
@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let fill = sample_diffuse(in_v.v_uv);
    let matte = sample_aux(in_v.v_uv);
    var factor: f32 = 1.0;
    switch (u.mode) {
        case 1u: {
            factor = clamp(matte.a, 0.0, 1.0);
        }
        case 2u: {
            factor = 1.0 - clamp(matte.a, 0.0, 1.0);
        }
        case 3u: {
            factor = clamp(dot(matte.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
        }
        case 4u: {
            factor = 1.0 - clamp(dot(matte.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
        }
        default: {
            factor = 1.0;
        }
    }
    return fill * factor;
}
"#;

pub(crate) fn parse_track_matte_mode_value(val: &serde_json::Value) -> Option<TrackMatteMode> {
    if let Some(n) = val.as_u64() {
        return match n {
            1 => Some(TrackMatteMode::Alpha),
            2 => Some(TrackMatteMode::AlphaInverted),
            3 => Some(TrackMatteMode::Luma),
            4 => Some(TrackMatteMode::LumaInverted),
            _ => None,
        };
    }
    if let Some(n) = val.as_i64() {
        return match n {
            1 => Some(TrackMatteMode::Alpha),
            2 => Some(TrackMatteMode::AlphaInverted),
            3 => Some(TrackMatteMode::Luma),
            4 => Some(TrackMatteMode::LumaInverted),
            _ => None,
        };
    }
    if let Some(f) = val.as_f64() {
        return match f.round() as i64 {
            1 => Some(TrackMatteMode::Alpha),
            2 => Some(TrackMatteMode::AlphaInverted),
            3 => Some(TrackMatteMode::Luma),
            4 => Some(TrackMatteMode::LumaInverted),
            _ => None,
        };
    }
    if let Some(s) = val.as_str() {
        let norm: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .collect();
        return match norm.as_str() {
            "1" | "alpha" | "alphamatte" => Some(TrackMatteMode::Alpha),
            "2" | "alphainverted" | "alphainv" | "invertedalpha" => {
                Some(TrackMatteMode::AlphaInverted)
            }
            "3" | "luma" | "lumamatte" | "luminance" => Some(TrackMatteMode::Luma),
            "4" | "lumainverted" | "lumainv" | "invertedluma" | "luminanceinverted" => {
                Some(TrackMatteMode::LumaInverted)
            }
            _ => None,
        };
    }
    if let Some(inner) = val.get("value") {
        return parse_track_matte_mode_value(inner);
    }
    None
}

pub(crate) fn lookup_track_matte_mode(
    map: &BTreeMap<String, serde_json::Value>,
) -> Option<Option<TrackMatteMode>> {
    for key in ["trackMatte", "matteType", "track_matte", "matte_type"] {
        if let Some(val) = map.get(key) {
            return Some(parse_track_matte_mode_value(val));
        }
    }
    None
}

pub(crate) fn parse_matte_track_index_value(
    sequence: &Sequence,
    val: &serde_json::Value,
) -> Option<usize> {
    if let Some(n) = val.as_u64() {
        return usize::try_from(n).ok();
    }
    if let Some(n) = val.as_i64()
        && n >= 0
    {
        return usize::try_from(n).ok();
    }
    if let Some(f) = val.as_f64()
        && f.is_finite()
        && f >= 0.0
    {
        return Some(f.round() as usize);
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if let Ok(idx) = trimmed.parse::<usize>() {
            return Some(idx);
        }
        return sequence
            .video_tracks
            .iter()
            .position(|t| t.id.to_string() == trimmed || t.name == trimmed);
    }
    if let Some(inner) = val.get("value") {
        return parse_matte_track_index_value(sequence, inner);
    }
    None
}

pub(crate) fn lookup_matte_track_index(
    sequence: &Sequence,
    map: &BTreeMap<String, serde_json::Value>,
) -> Option<usize> {
    for key in ["matteTrackIndex", "trackMatteIndex", "matte_track_index"] {
        if let Some(val) = map.get(key)
            && let Some(idx) = parse_matte_track_index_value(sequence, val)
        {
            return Some(idx);
        }
    }
    None
}

pub(crate) fn resolve_track_matte_spec(
    sequence: &Sequence,
    track: &zc_project::VideoTrack,
    clip: &VideoClip,
    track_idx: usize,
) -> Option<(TrackMatteMode, usize)> {
    let mode = lookup_track_matte_mode(&clip.preserved)
        .or_else(|| lookup_track_matte_mode(&clip.layer.preserved))
        .or_else(|| lookup_track_matte_mode(&track.preserved))
        .flatten()?;
    let matte_idx = lookup_matte_track_index(sequence, &clip.preserved)
        .or_else(|| lookup_matte_track_index(sequence, &clip.layer.preserved))
        .or_else(|| lookup_matte_track_index(sequence, &track.preserved))
        .unwrap_or_else(|| track_idx.saturating_add(1));
    if matte_idx >= sequence.video_tracks.len() || matte_idx == track_idx {
        return None;
    }
    Some((mode, matte_idx))
}

/// Whether `clip` is cut out by another track, which it then reads.
pub(crate) fn uses_track_matte(
    sequence: &Sequence,
    track: &zc_project::VideoTrack,
    clip: &VideoClip,
    track_idx: usize,
) -> bool {
    resolve_track_matte_spec(sequence, track, clip, track_idx).is_some()
}

pub(crate) fn collect_consumed_matte_tracks(
    sequence: &Sequence,
    track_limit: usize,
    base_frame: f64,
    any_solo: bool,
) -> HashSet<usize> {
    let mut consumed = HashSet::new();
    let limit = track_limit.min(sequence.video_tracks.len());
    for (track_idx, track) in sequence.video_tracks[..limit].iter().enumerate() {
        if !track.enabled || (any_solo && !track.solo) {
            continue;
        }
        for clip in &track.clips {
            if clip.length <= 0.0
                || base_frame < clip.start
                || base_frame >= clip.start + clip.length
            {
                continue;
            }
            if let Some((_, matte_idx)) = resolve_track_matte_spec(sequence, track, clip, track_idx)
            {
                consumed.insert(matte_idx);
            }
        }
    }
    consumed
}

impl ProjectRenderEngine {
    /// Renders a track's active clips into an offscreen transparent composition-space target
    /// to serve as a Track Matte (`Alpha` / `AlphaInverted` / `Luma` / `LumaInverted`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_track_as_matte(
        &mut self,
        project: &Project,
        sequence: &Sequence,
        plugins: &PluginRegistry,
        matte_track_idx: usize,
        base_frame: f64,
        eval_frame: f64,
        fps: f64,
        width: u32,
        height: u32,
        controls: &RefCell<BTreeMap<String, ExprValue>>,
        expr_stack: &RefCell<HashSet<String>>,
        visited_comps: &mut Vec<Uuid>,
        visited_tracks: &mut Vec<Uuid>,
        comp_depth: usize,
        shared_camera: Option<CameraParams>,
        temporal_depth: usize,
    ) -> Result<Option<RenderTarget>, RenderError> {
        let Some(matte_track) = sequence.video_tracks.get(matte_track_idx) else {
            return Ok(None);
        };
        if visited_tracks.len() >= MAX_COMPOSITION_DEPTH || visited_tracks.contains(&matte_track.id)
        {
            return Ok(None);
        }

        let mut matte_canvas =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        self.compositor
            .clear_target(&self.ctx, &matte_canvas, wgpu::Color::TRANSPARENT);

        visited_tracks.push(matte_track.id);
        for matte_clip in &matte_track.clips {
            if matte_clip.length <= 0.0
                || base_frame < matte_clip.start
                || base_frame >= matte_clip.start + matte_clip.length
            {
                continue;
            }
            let local_frame = eval_frame - matte_clip.start;
            let empty_props = BTreeMap::new();
            let raw_time = eval_clip_time_curve_raw(
                &matte_clip.time_curve,
                local_frame,
                fps,
                matte_clip.cut(),
            );
            let time_env = EvalEnv {
                frame: local_frame,
                abs_frame: eval_frame,
                time: raw_time,
                fps,
                sequence_resolution: sequence.resolution,
                project,
                sequence,
                plugins,
                controls,
                parent_props: &empty_props,
                active_clip_id: Some(matte_clip.id),
                cut: matte_clip.cut(),
                active_layer_id: Some(matte_clip.layer.id),
                active_object_id: None,
                active_effect_id: None,
                active_property_id: Some(format!("prop:clip:{}:time", matte_clip.id)),
                expr_stack,
            };
            let clip_time = eval_clip_time_with_env(&matte_clip.time_curve, &time_env);
            let clip_env = EvalEnv {
                frame: local_frame,
                abs_frame: eval_frame,
                time: clip_time,
                fps,
                sequence_resolution: sequence.resolution,
                project,
                sequence,
                plugins,
                controls,
                parent_props: &empty_props,
                active_clip_id: Some(matte_clip.id),
                cut: matte_clip.cut(),
                active_layer_id: Some(matte_clip.layer.id),
                active_object_id: None,
                active_effect_id: None,
                active_property_id: None,
                expr_stack,
            };
            match self.render_and_composite_layer(
                matte_canvas,
                &matte_clip.layer,
                Some(&matte_clip.time_curve),
                &clip_env,
                width,
                height,
                visited_comps,
                visited_tracks,
                comp_depth,
                Some(matte_track_idx),
                matte_track.is_3d,
                true,
                shared_camera,
                temporal_depth,
                None,
                None,
            ) {
                Ok(next) => matte_canvas = next,
                Err(err) => {
                    visited_tracks.pop();
                    return Err(err);
                }
            }
        }
        visited_tracks.pop();
        Ok(Some(matte_canvas))
    }

    /// Modulates a premultiplied composition-space fill target by a matte target using a
    /// dedicated GPU shader pass (`Alpha`, `AlphaInverted`, `Luma`, `LumaInverted`).
    pub(crate) fn apply_track_matte_gpu(
        &mut self,
        fill: &RenderTarget,
        matte: &RenderTarget,
        mode: TrackMatteMode,
    ) -> Result<RenderTarget, RenderError> {
        static TRACK_MATTE_WGSL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        let wgsl = TRACK_MATTE_WGSL
            .get_or_init(|| crate::effects::build_effect_wgsl(TRACK_MATTE_FRAGMENT_WGSL));

        let width = fill.width;
        let height = fill.height;
        let dst =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        let mut uniforms = crate::effects::EffectUniforms::from_params(&RegEffectParams::new(
            [width as f32, height as f32],
            0.0,
            0.0,
        ));
        uniforms.mode = mode as u32;

        let mut encoder = self.ctx.encoder();
        let targets = EffectTargets {
            input: &fill.view,
            output: &dst.view,
            aux: Some(&matte.view),
            aux2: None,
        };
        match self.effects.run_custom_wgsl(
            &self.ctx.device,
            &mut encoder,
            wgsl,
            &uniforms,
            &targets,
        ) {
            Ok(()) => {
                drop(encoder);
                Ok(dst)
            }
            Err(err) => {
                self.targets.release(dst);
                Err(RenderError::Effect(err.to_string()))
            }
        }
    }
}
