//! API-1 plugin audio effects: the mixer never links plugin machinery directly. The
//! application hands a [`PluginAudioProvider`] trait object to the mixing entry points;
//! module execution then happens where audio is already mixed off the UI thread, so
//! preview (which renders ahead in chunks) and export produce identical samples.
//!
//! Effects process the clip's contribution in blocks of [`PLUGIN_AUDIO_BLOCK_FRAMES`]
//! frames at the output sample rate, before the contribution is added to the mix. A
//! failing block becomes silence and the provider records the error for display; a
//! missing plugin silences the whole contribution without an error.

use std::collections::BTreeMap;

use serde_json::Value;
use zc_plugin::PluginRegistry;
use zc_project::PropertyTrack;

/// Fixed block length in frames (per channel) of one plugin audio call.
pub const PLUGIN_AUDIO_BLOCK_FRAMES: usize = 1024;

/// Why a plugin audio block could not be produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginAudioError {
    /// The plugin (or the contribution) is not installed/enabled: silence, no error shown.
    Missing,
    /// The module ran but failed or returned invalid data: silence, error shown.
    Failed(String),
}

impl std::fmt::Display for PluginAudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => write!(f, "plugin audio effect is not available"),
            Self::Failed(message) => write!(f, "{message}"),
        }
    }
}

/// Block layout and timeline position handed to a plugin audio contribution.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PluginAudioContext {
    /// Output sample rate in Hz.
    pub sample_rate: u32,
    /// Channel count of the interleaved block.
    pub channels: u32,
    /// Timeline position of the block start in seconds.
    pub position: f64,
}

/// Application-supplied bridge that processes audio blocks for plugin audio effects.
///
/// Implementations must be deterministic and thread-safe: the same input block must
/// produce the same output block in preview and export.
pub trait PluginAudioProvider: Send + Sync {
    /// Processes one block of interleaved samples (`frames * channels` values).
    /// `properties` holds the schema-coerced property values evaluated at the block start.
    /// Must return exactly as many samples as it received; returning the input unchanged
    /// is a valid passthrough.
    fn process_plugin_audio(
        &self,
        plugins: &PluginRegistry,
        effect_id: &str,
        properties: &Value,
        context: PluginAudioContext,
        samples: &[f32],
    ) -> Result<Vec<f32>, PluginAudioError>;

    /// Whether the contribution resolves at all. Missing contributions silence the clip
    /// without invoking the module.
    fn plugin_audio_available(&self, plugins: &PluginRegistry, effect_id: &str) -> bool;
}

/// One plugin audio effect instance flattened onto a mixed clip: namespaced effect id
/// (`plugin-id/contribution-id`), the enabled track and the parameter tracks.
#[derive(Debug, Clone, PartialEq)]
pub struct FlattenedPluginAudioEffect {
    pub effect_id: String,
    pub enabled: PropertyTrack,
    pub params: BTreeMap<String, PropertyTrack>,
}

/// Provider + registry snapshot pair threaded through the mixing entry points.
#[derive(Clone, Copy)]
pub struct PluginAudioMix<'a> {
    pub provider: &'a dyn PluginAudioProvider,
    pub plugins: &'a PluginRegistry,
}
