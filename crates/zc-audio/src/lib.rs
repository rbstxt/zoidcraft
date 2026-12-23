//! Clean-room audio decoding, resampling, offline stereo mixing, metering,
//! waveform peak caching, and sample-accurate playback clock for ZoidCraft.

#![forbid(unsafe_code)]

pub mod clock;
pub mod decode;
pub mod expr;
pub mod meter;
pub mod mixer;
mod mp4_edit;
pub mod plugin_audio;
pub mod waveform;

pub use clock::{AudioMixWindow, AudioOutputHandle, MasterPlaybackClock, PlaybackSnapshot};
pub use decode::{
    AudioBuffer, MAX_DECODED_AUDIO_SAMPLES, STANDARD_SAMPLE_RATE, decode_audio_bytes,
    decode_audio_file, decode_audio_shared, downmix_frame_to_stereo, encode_wav_f32_stereo,
    encode_wav_pcm16_stereo, f32_to_pcm16, resample_stereo, resample_stereo_48k,
    try_encode_wav_f32_stereo, try_encode_wav_pcm16_stereo,
};
pub use expr::{
    AudioExprContext, CompiledAudioExpr, compile_audio_expression, eval_audio_expression,
    eval_audio_expression_or_fallback, eval_compiled_audio_expression,
    eval_compiled_audio_expression_or_fallback,
};
pub use meter::{AudioMeterState, METER_ANALYSIS_WINDOW, METER_MIN_PX};
pub use mixer::{
    AudioClipScheduleItem, AudioClipTrackItem, ClipAudioSampleParams, FlattenedAudioClip,
    MAX_OFFLINE_MIX_SAMPLES, MAX_PRECOMP_AUDIO_DEPTH, apply_gain_and_pan,
    collect_flattened_audio_clips, collect_flattened_audio_clips_with_precomp,
    effective_playback_rate, mix_flattened_audio_clips, mix_offline_stereo,
    mix_offline_stereo_animated, mix_project_audio_with_precomps,
    mix_project_audio_with_precomps_filtered, project_has_active_audio_in_range,
    project_has_active_audio_in_range_with_precomp, try_mix_offline_stereo_animated,
    try_offline_total_samples,
};
pub use plugin_audio::{
    FlattenedPluginAudioEffect, PLUGIN_AUDIO_BLOCK_FRAMES, PluginAudioContext, PluginAudioError,
    PluginAudioMix, PluginAudioProvider,
};
pub use waveform::{DEFAULT_POINTS_PER_SEC, WaveformColumn, WaveformPeaks};

use thiserror::Error;

/// Errors produced by audio decoding, resampling, or live playback output.
#[derive(Debug, Error)]
pub enum AudioError {
    /// Input byte slice was empty.
    #[error("audio input is empty")]
    EmptyInput,

    /// Container probing failed.
    #[error("failed to probe audio container: {0}")]
    Probe(String),

    /// No audio stream existed in the probed media container.
    #[error("media container does not contain an audio track")]
    NoAudioTrack,

    /// Codec instantiation failed or codec is unsupported.
    #[error("unsupported or invalid audio codec: {0}")]
    UnsupportedCodec(String),

    /// Packet demuxing or audio decoding failed.
    #[error("audio decode error: {0}")]
    Decode(String),

    /// Stream had invalid channel count or sample rate metadata.
    #[error("invalid audio stream format: {0}")]
    InvalidFormat(String),

    /// No audio device was available for live output.
    #[error("no audio output device available")]
    NoOutputDevice,

    /// Live `cpal` output stream initialization or control failed.
    #[error("audio output device error: {0}")]
    OutputDevice(String),
}
