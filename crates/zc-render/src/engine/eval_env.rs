use super::*;

/// Immutable evaluation context threaded through property, 3D scene, and effect evaluation.
#[derive(Clone)]
pub(super) struct EvalEnv<'a> {
    pub(super) frame: f64,
    pub(super) abs_frame: f64,
    pub(super) time: f64,
    pub(super) fps: f64,
    pub(super) sequence_resolution: [u32; 2],
    pub(super) project: &'a Project,
    pub(super) sequence: &'a Sequence,
    pub(super) plugins: &'a PluginRegistry,
    pub(super) controls: &'a RefCell<BTreeMap<String, ExprValue>>,
    pub(super) parent_props: &'a BTreeMap<String, ExprValue>,
    pub(super) active_clip_id: Option<Uuid>,
    pub(super) active_layer_id: Option<Uuid>,
    pub(super) active_object_id: Option<Uuid>,
    pub(super) active_effect_id: Option<Uuid>,
    pub(super) active_property_id: Option<String>,
    pub(super) expr_stack: &'a RefCell<HashSet<String>>,
    /// Frames cut from the start and end of the active clip. Clocks add `cut[0]` to `frame` so a
    /// split or trim does not restart them.
    pub(super) cut: [f64; 2],
}

impl<'a> EvalEnv<'a> {
    /// Continuous frame clock counted from the clip's original start before any split or trim.
    #[inline]
    pub(super) fn clock_frame(&self) -> f64 {
        self.frame + self.cut[0]
    }

    /// Continuous clock in seconds (`clock_frame() / fps`).
    #[inline]
    pub(super) fn clock_time(&self) -> f64 {
        self.clock_frame() / self.fps.max(1.0)
    }

    /// Earliest clip-local frame reachable across a head cut or trim (`<= 0.0`).
    #[inline]
    pub(super) fn history_min_frame(&self) -> f64 {
        -self.cut[0].max(0.0)
    }

    pub(super) fn with_frame(&self, frame: f64) -> Self {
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

    pub(super) fn with_object(&self, object_id: Uuid) -> Self {
        Self {
            active_object_id: Some(object_id),
            ..self.clone()
        }
    }

    pub(super) fn with_effect(&self, effect_id: Uuid) -> Self {
        Self {
            active_effect_id: Some(effect_id),
            ..self.clone()
        }
    }

    pub(super) fn with_layer(&self, layer_id: Uuid) -> Self {
        Self {
            active_layer_id: Some(layer_id),
            active_object_id: None,
            active_effect_id: None,
            ..self.clone()
        }
    }

    pub(super) fn with_property(&self, property_id: String) -> Self {
        Self {
            active_property_id: Some(property_id),
            ..self.clone()
        }
    }

    pub(super) fn with_parent_props<'b>(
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
pub(super) struct TemporalEffectContext<'a> {
    pub(super) backdrop: &'a RenderTarget,
    pub(super) layer: &'a Layer,
    pub(super) track_idx: Option<usize>,
    pub(super) track_is_3d: bool,
    pub(super) transparent_background: bool,
    pub(super) shared_camera: Option<CameraParams>,
    pub(super) time_curve: Option<&'a PropertyTrack>,
    pub(super) prefix_effects: &'a [EffectInstance],
    pub(super) visited_comps: &'a mut Vec<Uuid>,
    pub(super) visited_tracks: &'a mut Vec<Uuid>,
    pub(super) comp_depth: usize,
    pub(super) depth: usize,
    pub(super) scene_override: Option<&'a Scene3DOverride<'a>>,
}

/// Cached Shader+ feedback outputs for one Custom Shader effect instance.
///
/// Outputs are keyed by integral clip-local frame. `input_key` hashes the complete serialized
/// project and the shader text; any edit restarts the history, matching Shader+'s pure-function
/// feedback semantics.
pub(super) struct ShaderFeedbackHistory {
    pub(super) input_key: u64,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) outputs: BTreeMap<i64, Arc<RenderTarget>>,
    pub(super) last_used: u64,
}
