use super::*;

/// Boolean mask combination mode for Shape+ layer masks (`zoidiumMasks`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskMode {
    #[default]
    Add,
    Subtract,
    Intersect,
}

impl MaskMode {
    #[must_use]
    pub fn from_token(token: &str) -> Self {
        match token.trim().to_ascii_lowercase().as_str() {
            "subtract" => Self::Subtract,
            "intersect" => Self::Intersect,
            _ => Self::Add,
        }
    }
}

/// Shape+ layer path mask attached to a layer (`zoidiumMasks`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerMask {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub mode: MaskMode,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub feather: f64,
    #[serde(default)]
    pub expansion: f64,
    #[serde(default = "default_one_f64")]
    pub opacity: f64,
    #[serde(default)]
    pub closed: bool,
    /// Shape+ edit lock (`locked`, default `false`).
    #[serde(default)]
    pub locked: bool,
    /// Shape+ overlay outline hex color (`outlineColor`, e.g. `"#58a6ff"`; empty falls back to UI palette).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub outline_color: String,
    #[serde(default)]
    pub vertex_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vertex_modes: BTreeMap<String, String>,
    pub path: PropertyTrack,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

/// Zoidium Scene3D backdrop settings (`zoidiumBackdropMode`/`Color`/`Opacity`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneBackdrop {
    #[serde(default)]
    pub mode: u32,
    #[serde(default)]
    pub color: [f64; 3],
    #[serde(default = "default_opacity_one")]
    pub opacity: PropertyTrack,
}

impl Default for SceneBackdrop {
    fn default() -> Self {
        Self {
            mode: 0,
            color: [0.0, 0.0, 0.0],
            opacity: default_opacity_one(),
        }
    }
}

/// Camera+ 3D layer transform & motion-blur multiplier tracks attached to any `Layer`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer3DProps {
    #[serde(default)]
    pub depth: PropertyTrack,
    #[serde(default)]
    pub rotation_x: PropertyTrack,
    #[serde(default)]
    pub rotation_y: PropertyTrack,
    #[serde(default = "default_opacity_one")]
    pub motion_blur_amount: PropertyTrack,
}

impl Default for Layer3DProps {
    fn default() -> Self {
        Self {
            depth: PropertyTrack::number(0.0),
            rotation_x: PropertyTrack::number(0.0),
            rotation_y: PropertyTrack::number(0.0),
            motion_blur_amount: PropertyTrack::number(1.0),
        }
    }
}

/// Camera+ per-camera motion blur parameters (`properties.motionBlur`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraMotionBlurParams {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_camera_mb_samples")]
    pub samples: u32,
    #[serde(default = "default_motion_blur_shutter")]
    pub shutter: PropertyTrack,
}

impl Default for CameraMotionBlurParams {
    fn default() -> Self {
        Self {
            enabled: false,
            samples: default_camera_mb_samples(),
            shutter: default_motion_blur_shutter(),
        }
    }
}

/// Zoidium marker-group palette (`plugins/core/marker-groups.js`).
pub const MARKER_GROUP_COLORS: [&str; 7] = [
    "#e0724f", "#d9a441", "#8fbf4d", "#4fb3bf", "#5b8def", "#9b7be0", "#d56fa8",
];

/// Group data copied onto each grouped marker, matching Zoidium's `zoidiumMarkerGroup` field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkerGroup {
    pub name: String,
    pub color: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

pub(crate) fn is_false(value: &bool) -> bool {
    !*value
}

pub(crate) fn valid_marker_group_color(color: &str) -> bool {
    let hex = color.strip_prefix('#').unwrap_or(color);
    hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Normalizes a group record using Zoidium's rules: trim names to 100 chars, lowercase valid
/// six-digit colors, and fall back to the first palette color.
#[must_use]
pub fn normalize_marker_group(name: &str, color: &str, hidden: bool) -> Option<MarkerGroup> {
    let name: String = name.trim().chars().take(100).collect();
    if name.is_empty() {
        return None;
    }
    let color = if valid_marker_group_color(color) {
        format!("#{}", color.trim_start_matches('#').to_ascii_lowercase())
    } else {
        MARKER_GROUP_COLORS[0].to_owned()
    };
    Some(MarkerGroup {
        name,
        color,
        hidden,
    })
}

/// Timeline marker on a sequence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub frame: f64,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<MarkerGroup>,
}

/// Canonical groups in first-use order. If copied markers carry stale copies of one group,
/// the first record wins, exactly as in Zoidium.
#[must_use]
pub fn marker_groups(markers: &[Marker]) -> Vec<MarkerGroup> {
    let mut out: Vec<MarkerGroup> = Vec::new();
    for group in markers.iter().filter_map(|marker| marker.group.as_ref()) {
        if !out.iter().any(|known| known.name == group.name) {
            out.push(group.clone());
        }
    }
    out
}

/// First unused `Group N` name.
#[must_use]
pub fn next_marker_group_name(markers: &[Marker]) -> String {
    let groups = marker_groups(markers);
    let mut index = 1usize;
    while groups
        .iter()
        .any(|group| group.name == format!("Group {index}"))
    {
        index += 1;
    }
    format!("Group {index}")
}

/// First unused group palette color, or Zoidium's wraparound choice when all are used.
#[must_use]
pub fn next_marker_group_color(markers: &[Marker]) -> String {
    let groups = marker_groups(markers);
    MARKER_GROUP_COLORS
        .iter()
        .find(|color| !groups.iter().any(|group| group.color == **color))
        .map_or_else(
            || MARKER_GROUP_COLORS[groups.len() % MARKER_GROUP_COLORS.len()].to_owned(),
            |color| (*color).to_owned(),
        )
}

/// Kind of Expressions+ Sequence Control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SequenceControlKind {
    #[default]
    Slider,
    Angle,
    Checkbox,
    Dropdown,
    Color,
    Point2D,
    Point3D,
}

/// Expressions+ Sequence Control (up to 256 per sequence).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SequenceControl {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: SequenceControlKind,
    pub track: PropertyTrack,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

impl SequenceControl {
    /// Dropdown item labels stored in CM3-compatible `items` metadata. Both the native
    /// semicolon-separated string and JSON array forms are accepted for imported projects.
    #[must_use]
    pub fn dropdown_items(&self) -> Vec<String> {
        let parse_array = |items: &[serde_json::Value]| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        };
        let mut items = match self.preserved.get("items") {
            Some(serde_json::Value::String(text)) => text
                .split(';')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(ToOwned::to_owned)
                .collect(),
            Some(serde_json::Value::Array(items)) => parse_array(items),
            _ => Vec::new(),
        };
        if items.is_empty() {
            items = default_dropdown_items();
        }
        items
    }
}

/// Default labels for a newly created dropdown Sequence Control.
#[must_use]
pub fn default_dropdown_items() -> Vec<String> {
    vec![
        "Option 1".to_owned(),
        "Option 2".to_owned(),
        "Option 3".to_owned(),
    ]
}

/// Serializes dropdown labels in CM3's native semicolon-separated `items` metadata format.
#[must_use]
pub fn dropdown_items_metadata(items: &[String]) -> String {
    items
        .iter()
        .map(|item| item.trim().replace(';', ","))
        .filter(|item| !item.is_empty())
        .collect::<Vec<_>>()
        .join(";")
}

/// Composition timeline containing bottom-to-top video tracks and stereo audio tracks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sequence {
    pub id: Uuid,
    pub name: String,
    #[serde(default = "default_resolution")]
    pub resolution: [u32; 2],
    #[serde(default = "default_fps")]
    pub fps: u32,
    #[serde(default)]
    pub length_frames: f64,
    #[serde(default = "default_background_color")]
    pub background_color: [f32; 4],
    #[serde(default)]
    pub motion_blur: MotionBlurSettings,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub controls: Vec<SequenceControl>,
    /// Rendered bottom-to-top (`index 0` is background, `N - 1` is foreground).
    #[serde(default)]
    pub video_tracks: Vec<VideoTrack>,
    #[serde(default)]
    pub audio_tracks: Vec<AudioTrack>,
    /// Stable UUID clip link groups keyed by link group ID.
    #[serde(default)]
    pub clip_links: BTreeMap<u32, Vec<Uuid>>,
    /// Exact floating-point sequence frame rate when fractional (e.g. `29.97`, `23.976`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact_fps: Option<f64>,
    /// Shape+ layer masks (`zoidiumMasks`) indexed by `Layer.id`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layer_masks: BTreeMap<Uuid, Vec<LayerMask>>,
    /// Precomp+ frame offsets (`offset`) indexed by `Layer.id`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub precomp_offsets: BTreeMap<Uuid, f64>,
    /// Full 3D camera object trees for Camera+ `CameraLayer` (type 9) indexed by `Layer.id`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub camera_layer_objects: BTreeMap<Uuid, Vec<Object3D>>,
    /// Scene3D backdrop settings (`zoidiumBackdropMode`/`Color`/`Opacity`) indexed by `Layer.id`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scene_backdrops: BTreeMap<Uuid, SceneBackdrop>,
    /// Camera+ 3D layer transform properties (`depth`/`rotationX`/`rotationY`/`motionBlurAmount`) indexed by `Layer.id`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layer_3d_props: BTreeMap<Uuid, Layer3DProps>,
    /// Layer Input stable track identifiers (`_zoidiumLayerInputId`) indexed by `VideoTrack.id`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub track_layer_input_ids: BTreeMap<Uuid, String>,
    /// Effect IDs marked `zoidiumBypassed: true` (independent of `EffectInstance.enabled`).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub bypassed_effects: BTreeSet<Uuid>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

impl Default for Sequence {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: "Sequence".to_owned(),
            resolution: default_resolution(),
            fps: default_fps(),
            length_frames: 0.0,
            background_color: default_background_color(),
            motion_blur: MotionBlurSettings::default(),
            markers: Vec::new(),
            controls: Vec::new(),
            video_tracks: Vec::new(),
            audio_tracks: Vec::new(),
            clip_links: BTreeMap::new(),
            exact_fps: None,
            layer_masks: BTreeMap::new(),
            precomp_offsets: BTreeMap::new(),
            camera_layer_objects: BTreeMap::new(),
            scene_backdrops: BTreeMap::new(),
            layer_3d_props: BTreeMap::new(),
            track_layer_input_ids: BTreeMap::new(),
            bypassed_effects: BTreeSet::new(),
            preserved: BTreeMap::new(),
        }
    }
}

/// Video track rendered in bottom-to-top order (`0 -> N-1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoTrack {
    pub id: Uuid,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub locked: bool,
    /// Camera+ 3D track flag (`track3d`).
    #[serde(default)]
    pub is_3d: bool,
    #[serde(default)]
    pub clips: Vec<VideoClip>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

/// Audio track mixed into 48 kHz stereo PCM.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioTrack {
    pub id: Uuid,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub clips: Vec<AudioClip>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

/// Timeline clip hosting a compositing `Layer`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoClip {
    pub id: Uuid,
    pub name: String,
    pub start: f64,
    pub length: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    pub time_curve: PropertyTrack,
    pub layer: Layer,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

/// `preserved` key of a clip holding `[head, tail]`: the frames cut from its start and end by
/// splits and trims. `head` offsets the clip's clocks (expression `frame`, wiggle, shake) so
/// they keep counting from the old start; a negative `head` means the start was extended.
pub const CLIP_CUT_KEY: &str = "zoidcraftCut";

/// Reads [`CLIP_CUT_KEY`] from a clip's `preserved` map (`[0, 0]` when never cut).
#[must_use]
pub fn clip_cut(preserved: &BTreeMap<String, serde_json::Value>) -> [f64; 2] {
    let at = |i: usize| {
        preserved
            .get(CLIP_CUT_KEY)
            .and_then(|v| v.get(i))
            .and_then(serde_json::Value::as_f64)
            .filter(|f| f.is_finite())
            .unwrap_or(0.0)
    };
    [at(0), at(1)]
}

/// Stores or clears [`CLIP_CUT_KEY`] in a clip's `preserved` map.
pub fn set_clip_cut(preserved: &mut BTreeMap<String, serde_json::Value>, cut: [f64; 2]) {
    let head = if cut[0].is_finite() && cut[0].abs() >= 1e-9 {
        cut[0]
    } else {
        0.0
    };
    let tail = if cut[1].is_finite() && cut[1] >= 1e-9 {
        cut[1]
    } else {
        0.0
    };
    if head == 0.0 && tail == 0.0 {
        preserved.remove(CLIP_CUT_KEY);
    } else {
        preserved.insert(CLIP_CUT_KEY.to_owned(), serde_json::json!([head, tail]));
    }
}

impl VideoClip {
    /// Frames cut from the start and end of this clip (see [`CLIP_CUT_KEY`]).
    #[must_use]
    pub fn cut(&self) -> [f64; 2] {
        clip_cut(&self.preserved)
    }
}

impl AudioClip {
    /// Frames cut from the start and end of this clip (see [`CLIP_CUT_KEY`]).
    #[must_use]
    pub fn cut(&self) -> [f64; 2] {
        clip_cut(&self.preserved)
    }
}

/// Timeline clip hosting stereo audio gain/pan parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioClip {
    pub id: Uuid,
    pub name: String,
    pub start: f64,
    pub length: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    pub time_curve: PropertyTrack,
    pub audio: AudioClipData,
    /// Plugin audio effect chain, applied in order before mixing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectInstance>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

/// Audio clip object parameters (volume and equal-power stereo pan).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioClipData {
    pub name: String,
    pub volume: PropertyTrack,
    pub pan: PropertyTrack,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

impl Default for AudioClipData {
    fn default() -> Self {
        Self {
            name: "Audio".to_owned(),
            volume: PropertyTrack::number(1.0),
            pan: PropertyTrack::number(0.0),
            preserved: BTreeMap::new(),
        }
    }
}
