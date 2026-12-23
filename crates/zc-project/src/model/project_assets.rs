use super::*;

/// Top-level ZoidCraft project document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default = "default_project_version")]
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub assets: BTreeMap<String, AssetRecord>,
    #[serde(default)]
    pub media: Vec<MediaItem>,
    pub sequence: Sequence,
    /// Nested compositions managed by Precomp+.
    #[serde(default)]
    pub compositions: BTreeMap<Uuid, Sequence>,
    /// Mapping from Zoidium Precomp+ string composition IDs (e.g. `"comp-..."`) to `compositions` UUIDs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub composition_ids: BTreeMap<String, Uuid>,
    /// Required plugin IDs (e.g. `"expressions-plus"`, `"precomp-plus"`).
    #[serde(default)]
    pub plugin_requirements: BTreeSet<String>,
    /// Plugin versions recorded when the project was last saved (e.g. `"expressions-plus" -> "1.2.0"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plugin_versions: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from_pz_version: Option<u32>,
    /// Unrecognized fields preserved across save/load round-trips.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

impl Project {
    /// Creates the canonical Zoidium / CM3 starter project:
    /// 1920x1080 @ 30fps, 180 frames (6s), 1 video track (`V1`) containing a 3D Scene clip
    /// with a single Perspective Camera named `"Camera"` at `[0, 0, 80]`, and 1 empty audio
    /// track (`A1`).
    #[must_use]
    pub fn new_cm3_default() -> Self {
        let fps = 30u32;
        let length_frames = 180.0;
        let resolution = [1920, 1080];

        let mut camera = Object3D::new_perspective_camera();
        camera.name = "Camera".to_owned();

        let scene_layer = Layer::new_scene_3d(resolution, vec![camera]);
        let clip = VideoClip {
            id: Uuid::new_v4(),
            name: "Scene".to_owned(),
            start: 0.0,
            length: length_frames,
            link: None,
            media: None,
            time_curve: PropertyTrack::linear_time_curve(length_frames, fps),
            layer: scene_layer,
            preserved: BTreeMap::new(),
        };

        let video_track = VideoTrack {
            id: Uuid::new_v4(),
            name: "V1".to_owned(),
            enabled: true,
            solo: false,
            locked: false,
            is_3d: false,
            clips: vec![clip],
            preserved: BTreeMap::new(),
        };

        let audio_track = AudioTrack {
            id: Uuid::new_v4(),
            name: "A1".to_owned(),
            enabled: true,
            muted: false,
            solo: false,
            locked: false,
            clips: Vec::new(),
            preserved: BTreeMap::new(),
        };

        let sequence = Sequence {
            id: Uuid::new_v4(),
            name: "Sequence".to_owned(),
            resolution,
            fps,
            length_frames,
            background_color: [0.0, 0.0, 0.0, 1.0],
            motion_blur: MotionBlurSettings::default(),
            markers: Vec::new(),
            controls: Vec::new(),
            video_tracks: vec![video_track],
            audio_tracks: vec![audio_track],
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
        };

        Self {
            version: PROJECT_SCHEMA_VERSION,
            name: "project".to_owned(),
            assets: BTreeMap::new(),
            media: Vec::new(),
            sequence,
            compositions: BTreeMap::new(),
            composition_ids: BTreeMap::new(),
            plugin_requirements: BTreeSet::new(),
            plugin_versions: BTreeMap::new(),
            imported_from_pz_version: None,
            preserved: BTreeMap::new(),
        }
    }

    /// Inserts or replaces an embedded binary asset, computing its SHA-256 digest and size.
    pub fn insert_binary_asset(
        &mut self,
        kind: AssetKind,
        filename: impl Into<String>,
        bytes: Vec<u8>,
    ) -> String {
        let digest = sha256_hex(&bytes);
        self.insert_binary_asset_prehashed(kind, filename, None, bytes, digest)
    }

    /// Inserts or replaces an embedded binary asset using a pre-computed 64-character ASCII hex
    /// SHA-256 digest when valid, avoiding synchronous re-hashing of large media payloads on the
    /// UI thread (falls back to [`sha256_hex`] if `sha256` is not a valid 64-hex digest).
    ///
    /// Preserves an optional canonical `url` (e.g. local disk path) so media decoders can open
    /// the original file directly without spilling large embedded buffers to temporary files.
    pub fn insert_binary_asset_prehashed(
        &mut self,
        kind: AssetKind,
        filename: impl Into<String>,
        url: Option<String>,
        bytes: Vec<u8>,
        sha256: String,
    ) -> String {
        let digest = if sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            if sha256.bytes().any(|b| b.is_ascii_uppercase()) {
                sha256.to_ascii_lowercase()
            } else {
                sha256
            }
        } else {
            sha256_hex(&bytes)
        };
        let size = bytes.len() as u64;
        let record = AssetRecord {
            id: digest.clone(),
            kind,
            source: AssetSource::File,
            filename: filename.into(),
            url,
            external: false,
            bytes: Some(bytes.into()),
            missing: false,
            sha256: digest.clone(),
            size,
            preserved: BTreeMap::new(),
        };
        self.assets.insert(digest.clone(), record);
        digest
    }

    /// Inserts or replaces an external file-linked asset without buffering its bytes into RAM
    /// (for large local media files that should stream directly from disk and must not count
    /// against embedded archive memory limits).
    ///
    /// Derives a deterministic 64-character lowercase hex identifier from `sha256_seed`
    /// (e.g. canonical path + size + mtime) and sets `external: true`, `bytes: None`,
    /// `missing: false`, `url: Some(url)`, `sha256: id`, and `size`.
    pub fn insert_external_asset(
        &mut self,
        kind: AssetKind,
        filename: impl Into<String>,
        url: String,
        size: u64,
        sha256_seed: &str,
    ) -> String {
        let id = sha256_hex(sha256_seed.as_bytes());
        let record = AssetRecord {
            id: id.clone(),
            kind,
            source: AssetSource::File,
            filename: filename.into(),
            url: Some(url),
            external: true,
            bytes: None,
            missing: false,
            sha256: id.clone(),
            size,
            preserved: BTreeMap::new(),
        };
        self.assets.insert(id.clone(), record);
        id
    }
}

/// Asset category matching CM3's `AssetType` enum (`0..5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Image,
    Font,
    Geometry,
    Av,
    Shader,
    #[default]
    Misc,
}

impl AssetKind {
    #[must_use]
    pub const fn from_cm3_id(id: u32) -> Self {
        match id {
            0 => Self::Image,
            1 => Self::Font,
            2 => Self::Geometry,
            3 => Self::Av,
            4 => Self::Shader,
            _ => Self::Misc,
        }
    }

    #[must_use]
    pub const fn cm3_id(self) -> u32 {
        match self {
            Self::Image => 0,
            Self::Font => 1,
            Self::Geometry => 2,
            Self::Av => 3,
            Self::Shader => 4,
            Self::Misc => 5,
        }
    }
}

/// Asset origin matching CM3's `AssetSource` enum (`1..4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetSource {
    #[default]
    File,
    Archive,
    Preset,
    Cloud,
}

impl AssetSource {
    #[must_use]
    pub const fn from_cm3_id(id: u32) -> Self {
        match id {
            1 => Self::File,
            2 => Self::Archive,
            3 => Self::Preset,
            4 => Self::Cloud,
            _ => Self::File,
        }
    }

    #[must_use]
    pub const fn cm3_id(self) -> u32 {
        match self {
            Self::File => 1,
            Self::Archive => 2,
            Self::Preset => 3,
            Self::Cloud => 4,
        }
    }
}

/// Binary or external asset entry stored in `Project.assets`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetRecord {
    pub id: String,
    #[serde(default)]
    pub kind: AssetKind,
    #[serde(default)]
    pub source: AssetSource,
    pub filename: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub external: bool,
    /// Raw binary bytes stored in `assets/<id>` inside `.zcraft` archives (never embedded in JSON).
    /// Shared, so cloning a project for undo, export or background rendering copies no media.
    #[serde(skip)]
    pub bytes: Option<Arc<[u8]>>,
    #[serde(default)]
    pub missing: bool,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

/// Entry in the project media library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    #[serde(default)]
    pub kind: AssetKind,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

/// Sequence-level multisample motion blur settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionBlurSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_motion_blur_samples")]
    pub samples: PropertyTrack,
    #[serde(default = "default_motion_blur_shutter")]
    pub shutter: PropertyTrack,
    /// Camera+ motion blur frame tracking mode (`0=auto, 1=previous, 2=next`).
    #[serde(
        default = "default_motion_blur_track_frame",
        deserialize_with = "deserialize_option_track_or_number"
    )]
    pub track_frame: PropertyTrack,
    /// Camera+ motion blur sensitivity (`0..200`, default `100`).
    #[serde(
        default = "default_motion_blur_sensitivity",
        deserialize_with = "deserialize_number_track_or_number"
    )]
    pub sensitivity: PropertyTrack,
}

impl Default for MotionBlurSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            samples: default_motion_blur_samples(),
            shutter: default_motion_blur_shutter(),
            track_frame: default_motion_blur_track_frame(),
            sensitivity: default_motion_blur_sensitivity(),
        }
    }
}
