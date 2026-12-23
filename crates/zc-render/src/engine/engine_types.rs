use super::*;

/// Single effect verification record produced by [`ProjectRenderEngine::selftest_all_effects`].
#[derive(Debug, Clone)]
pub struct EffectSelfTestEntry {
    pub effect_id: String,
    pub is_plugin: bool,
    pub passed: bool,
    pub bypassed: bool,
    pub non_zero_pixels: usize,
    pub error: Option<String>,
}

/// Complete verification summary returned by [`ProjectRenderEngine::selftest_all_effects`].
#[derive(Debug, Clone)]
pub struct EffectSelfTestReport {
    pub width: u32,
    pub height: u32,
    pub standard_total: usize,
    pub standard_passed: usize,
    pub plugin_total: usize,
    pub plugin_passed: usize,
    pub default_scene_non_black_pixels: usize,
    pub default_scene_passed: bool,
    pub entries: Vec<EffectSelfTestEntry>,
}

impl EffectSelfTestReport {
    /// Returns `true` when every standard effect, every GPU plugin effect, and the
    /// default CM3 3D scene passed with non-empty GPU output.
    #[must_use]
    pub fn all_passed(&self) -> bool {
        self.standard_passed == self.standard_total
            && self.plugin_passed == self.plugin_total
            && self.default_scene_passed
    }
}

/// Optional interactive viewport overrides for desktop Editing Camera & selection overlays.
#[derive(Debug, Clone, Default)]
pub struct RenderOverrides {
    /// When set, the matching `VideoClip` (by UUID) renders using `editing_camera` and
    /// displays the CM3 editing grid + selection AABB wireframe (unless `is_scene_camera_override`
    /// is `true`).
    pub editing_camera_clip_id: Option<Uuid>,
    /// Interactive Editing Camera (or explicit Scene Camera override) overriding the active 3D scene camera.
    pub editing_camera: Option<CameraParams>,
    /// Selected 3D object UUIDs whose combined world AABB is drawn as a wireframe when
    /// Editing Camera is active.
    pub selected_object_ids: Vec<Uuid>,
    /// When `true`, `editing_camera` represents a Scene Camera Switcher preview rather than
    /// Editing Camera mode, so effects remain enabled and editor grid/wireframes are NOT drawn.
    pub is_scene_camera_override: bool,
}

/// How per-layer render times were measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderTimeMeasurement {
    /// CPU wall time spent evaluating layers and encoding their GPU commands.
    #[default]
    CpuEncode,
    /// GPU elapsed time measured with timestamp queries.
    GpuTimestamp,
}

/// Cost of the last preview frame, keyed by timeline track and clip ids.
#[derive(Debug, Clone, Default)]
pub struct RenderTimeReport {
    pub measurement: RenderTimeMeasurement,
    pub tracks: BTreeMap<String, f32>,
    pub clips: BTreeMap<String, f32>,
}

#[derive(Debug)]
pub(crate) struct RenderTimestampSpan {
    pub(crate) clip_id: String,
    pub(crate) track_id: String,
    pub(crate) start_query: u32,
}

/// Frame-level rendering options (transparent alpha export + optional viewport overrides).
#[derive(Debug, Clone, Default)]
pub struct RenderFrameOptions {
    /// When `true`, clears the root sequence canvas to transparent `[0, 0, 0, 0]`
    /// instead of `sequence.background_color` (for alpha PNG / VP9 yuva420p export).
    pub transparent_background: bool,
    /// Optional interactive Editing Camera & selection wireframe overrides.
    pub overrides: Option<RenderOverrides>,
}

pub(crate) struct Scene3DOverride<'a> {
    pub(crate) editing_camera: CameraParams,
    pub(crate) selected_object_ids: &'a [Uuid],
    pub(crate) show_editor_overlays: bool,
}
