use super::*;

/// Immutable evaluation context threaded through property, 3D scene, and effect evaluation.
#[derive(Clone)]
pub(crate) struct EvalEnv<'a> {
    pub(crate) frame: f64,
    pub(crate) abs_frame: f64,
    pub(crate) time: f64,
    pub(crate) fps: f64,
    pub(crate) sequence_resolution: [u32; 2],
    pub(crate) project: &'a Project,
    pub(crate) sequence: &'a Sequence,
    pub(crate) plugins: &'a PluginRegistry,
    pub(crate) controls: &'a RefCell<BTreeMap<String, ExprValue>>,
    pub(crate) parent_props: &'a BTreeMap<String, ExprValue>,
    pub(crate) active_clip_id: Option<Uuid>,
    pub(crate) active_layer_id: Option<Uuid>,
    pub(crate) active_object_id: Option<Uuid>,
    pub(crate) active_effect_id: Option<Uuid>,
    pub(crate) active_property_id: Option<String>,
    pub(crate) expr_stack: &'a RefCell<HashSet<String>>,
    /// Frames cut from the start and end of the active clip. Clocks add `cut[0]` to `frame` so a
    /// split or trim does not restart them.
    pub(crate) cut: [f64; 2],
}

impl<'a> EvalEnv<'a> {
    /// Continuous frame clock counted from the clip's original start before any split or trim.
    #[inline]
    pub(crate) fn clock_frame(&self) -> f64 {
        self.frame + self.cut[0]
    }

    /// Continuous clock in seconds (`clock_frame() / fps`).
    #[inline]
    pub(crate) fn clock_time(&self) -> f64 {
        self.clock_frame() / self.fps.max(1.0)
    }

    /// Earliest clip-local frame reachable across a head cut or trim (`<= 0.0`).
    #[inline]
    pub(crate) fn history_min_frame(&self) -> f64 {
        -self.cut[0].max(0.0)
    }

    pub(crate) fn with_frame(&self, frame: f64) -> Self {
        let delta = frame - self.frame;
        let abs_frame = self.abs_frame + delta;
        let fps = self.fps.max(1.0);
        Self {
            frame,
            abs_frame,
            time: (self.time + delta / fps).max(0.0),
            ..self.clone()
        }
    }

    pub(crate) fn with_object(&self, object_id: Uuid) -> Self {
        Self {
            active_object_id: Some(object_id),
            ..self.clone()
        }
    }

    pub(crate) fn with_effect(&self, effect_id: Uuid) -> Self {
        Self {
            active_effect_id: Some(effect_id),
            ..self.clone()
        }
    }

    pub(crate) fn with_layer(&self, layer_id: Uuid) -> Self {
        Self {
            active_layer_id: Some(layer_id),
            active_object_id: None,
            active_effect_id: None,
            ..self.clone()
        }
    }

    pub(crate) fn with_property(&self, property_id: String) -> Self {
        Self {
            active_property_id: Some(property_id),
            ..self.clone()
        }
    }

    pub(crate) fn with_parent_props<'b>(
        &'b self,
        parent_props: &'b BTreeMap<String, ExprValue>,
    ) -> EvalEnv<'b>
    where
        'a: 'b,
    {
        EvalEnv {
            frame: self.frame,
            abs_frame: self.abs_frame,
            time: self.time,
            fps: self.fps,
            sequence_resolution: self.sequence_resolution,
            project: self.project,
            sequence: self.sequence,
            plugins: self.plugins,
            controls: self.controls,
            parent_props,
            active_clip_id: self.active_clip_id,
            active_layer_id: self.active_layer_id,
            active_object_id: self.active_object_id,
            active_effect_id: self.active_effect_id,
            active_property_id: self.active_property_id.clone(),
            expr_stack: self.expr_stack,
            cut: self.cut,
        }
    }
}

/// Context allowing temporal layer effects (`echo`, `smartmotionblur`, `timeoffset`,
/// `posterizetime`, `timeremap`, `timedisplacement`, `ccwidetime`, `timedifference`,
/// `vhs`, `datamosh`, and Shader+ `timeSample`) to sample neighbor frames
/// of the active layer without infinite recursion.
pub(crate) struct TemporalEffectContext<'a> {
    pub(crate) backdrop: &'a RenderTarget,
    pub(crate) layer: &'a Layer,
    pub(crate) track_idx: Option<usize>,
    pub(crate) track_is_3d: bool,
    pub(crate) transparent_background: bool,
    pub(crate) shared_camera: Option<CameraParams>,
    pub(crate) time_curve: Option<&'a PropertyTrack>,
    pub(crate) prefix_effects: &'a [EffectInstance],
    pub(crate) visited_comps: &'a mut Vec<Uuid>,
    pub(crate) visited_tracks: &'a mut Vec<Uuid>,
    pub(crate) comp_depth: usize,
    pub(crate) depth: usize,
    pub(crate) scene_override: Option<&'a Scene3DOverride<'a>>,
}

/// Cached Shader+ feedback outputs for one Custom Shader effect instance.
///
/// Outputs are keyed by integral clip-local frame. `input_key` hashes the complete serialized
/// project and the shader text; any edit restarts the history, matching Shader+'s pure-function
/// feedback semantics.
pub(crate) struct ShaderFeedbackHistory {
    pub(crate) input_key: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) outputs: BTreeMap<i64, Arc<RenderTarget>>,
    pub(crate) last_used: u64,
}
