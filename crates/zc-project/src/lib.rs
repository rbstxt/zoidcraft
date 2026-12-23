#![forbid(unsafe_code)]
#![recursion_limit = "512"]

//! Clean-room project data model, effect catalog, crash-safe atomic file I/O,
//! native `.zcraft` archive codec, and best-effort `.pz` (ClipMaker 3) importer
//! for ZoidCraft.

pub mod atomic;
pub mod effects;
pub mod model;
pub mod pz_clipboard;
pub mod pz_export;
pub mod pz_import;
mod sanitize;
pub mod sha256;
pub mod zcraft;

use thiserror::Error;

pub use atomic::{write_atomic, write_atomic_with};
pub use effects::{
    ASCII_CHARSET_ITEMS, ASCII_FONT_ITEMS, EffectCategory, EffectDescriptor, STANDARD_EFFECT_IDS,
    TRACERY_BOX_FILL_ITEMS, TRACERY_BOX_SHAPE_ITEMS, TRACERY_DETECTION_QUALITY_ITEMS,
    TRACERY_GRID_MODE_ITEMS, TRACERY_LABEL_MODE_ITEMS, TRACERY_LINE_TYPE_ITEMS,
    TRACERY_MARKER_SHAPE_ITEMS, ZOIDIUM_PLUGIN_EFFECT_IDS, ZSMB_QUALITY_ITEMS,
    create_custom_shader, create_effect_by_id, create_effect_group, create_standard_effect,
    create_zoidium_effect, effect_option_index, effect_option_items, find_effect_descriptor,
    standard_effect_catalog, zoidium_effect_catalog, zoidium_effect_plugin_id,
};
pub use model::{
    AssetKind, AssetRecord, AssetSource, AudioClip, AudioClipData, AudioTrack, CLIP_CUT_KEY,
    CM3_BLEND_MODE_TOKENS, CameraData, CameraDofParams, CameraKind, CameraMotionBlurParams,
    CameraShakeParams, CameraVibrateParams, CompatMode, CustomPbrMaterial, CustomProperty, DrawOp,
    EffectInstance, EffectKind, EulerOrder, FollowConstraint, GradientStop, ImagePlusMaterial,
    Layer, Layer3DProps, LayerKind, LayerMask, LightData, LightKind, MARKER_GROUP_COLORS, Marker,
    MarkerGroup, MaskMode, MatcapMaterial, MaterialSpec, MediaItem, ModelData, MotionBlurSettings,
    Object3D, Object3DKind, ObjectConstraints, ParticlesData, PbrPlusMaterial, PresetShapeKind,
    Project, PropertyKeyframe, PropertyTrack, PropertyValue, SceneBackdrop, Sequence,
    SequenceControl, SequenceControlKind, Shape2DKind, Shape2DNode, Shape3DKind, StaticBehavior,
    Text3DAlign, Text3DData, TextureMaterial, TrackToConstraint, VideoClip, VideoMaterial,
    VideoTrack, clip_cut, cm3_blend_mode_from_index, default_dropdown_items,
    dropdown_items_metadata, marker_groups, next_marker_group_color, next_marker_group_name,
    normalize_blend_mode_token, normalize_marker_group, set_clip_cut,
};
pub use pz_clipboard::{
    MAX_CLIPBOARD_JSON_BYTES, PzClipboardClip, PzClipboardHint, PzClipboardParseResult,
    PzClipboardPayload, parse_effect_preset_json, parse_path_track_json, parse_pz_clipboard_text,
    serialize_path_track_json, serialize_pz_clips_json, serialize_pz_effects_json,
    serialize_pz_masks_json, serialize_pz_material_json, serialize_pz_objects3d_json,
    serialize_pz_property_track_json,
};
pub use pz_export::{export_pz, export_pz_to_bytes, export_pz_to_writer};
pub use pz_import::{PzImportResult, import_pz, import_pz_from_bytes};
pub use sanitize::sanitize_loaded_project;
pub use sha256::{
    cm3_asset_key, cm3_asset_key_from_bytes, sha256_bytes, sha256_hex, sha256_hex_from_bytes,
};
pub use uuid::Uuid;
pub use zcraft::{
    IntegrityEntry, MAX_ARCHIVE_ENTRIES, MAX_JSON_ENTRY_BYTES, MAX_JSON_NESTING_DEPTH,
    MAX_RETAINED_ASSET_BYTES, MAX_UNCOMPRESSED_ARCHIVE_BYTES, ManifestPluginRequirement,
    ZcraftMeta, load_zcraft, load_zcraft_from_bytes, save_zcraft, save_zcraft_cancellable,
    save_zcraft_to_bytes, save_zcraft_to_writer, validate_finite_floats,
};

/// Errors produced by project serialization, atomic I/O, archive validation, and `.pz` import.
#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid or unsafe archive path: {0:?}")]
    InvalidArchivePath(String),

    #[error("disallowed archive entry type {kind} for path {path:?}")]
    DisallowedEntryType { path: String, kind: String },

    #[error("uncompressed archive exceeds limit of {limit_bytes} bytes")]
    ArchiveTooLarge { limit_bytes: u64 },

    #[error("JSON entry {entry:?} exceeds limit of {limit_bytes} bytes")]
    JsonEntryTooLarge { entry: String, limit_bytes: u64 },

    #[error("archive exceeds maximum entry count of {limit}")]
    TooManyEntries { limit: usize },

    #[error("JSON nesting depth exceeds maximum of {max_depth}")]
    JsonNestingTooDeep { max_depth: usize },

    #[error("missing required archive entry: {0}")]
    MissingEntry(&'static str),

    #[error("integrity mismatch for {entry:?}: expected {expected}, got {actual}")]
    IntegrityMismatch {
        entry: String,
        expected: String,
        actual: String,
    },

    #[error("unsupported or malformed project format: {0}")]
    UnsupportedFormat(String),

    #[error("operation cancelled")]
    Cancelled,
}
