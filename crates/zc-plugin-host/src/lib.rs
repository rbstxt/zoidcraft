//! Sandboxed WebAssembly plugin execution and typed plugin block codecs.
//!
//! The host intentionally knows nothing about ZoidCraft projects. It only executes the
//! deterministic `(ptr, len) -> packed(ptr, len)` ABI described in `docs/plugins.md` and
//! validates the four plugin payload kinds.

#![forbid(unsafe_code)]

mod block;
mod runtime;
mod typed;

pub use block::{decode_block, encode_block, plugin_error};
pub use runtime::{Limits, Module, Output};
pub use typed::{
    AudioInput, CommandOutput, GeometryMesh, ImporterAsset, ImporterOutput, MAX_GEOMETRY_VERTICES,
    decode_audio_output, decode_command_output, decode_geometry_output, decode_importer_output,
    encode_audio_input, encode_command_input, encode_geometry_input, encode_importer_input,
};

use std::error::Error;
use std::fmt;

/// Errors produced while validating, instantiating, calling, or decoding a plugin module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    /// The WebAssembly binary failed validation or translation.
    Compile(String),
    /// The module violates the sandbox ABI before a call is made.
    InvalidModule(String),
    /// A required export is absent or has the wrong kind.
    MissingExport(String),
    /// An exported function has the wrong type.
    InvalidSignature(String),
    /// The module could not be instantiated within the configured limits.
    Instantiate(String),
    /// The module `start` function trapped or exhausted its validation budget.
    Start(String),
    /// Execution exhausted the configured fuel budget.
    FuelExhausted,
    /// The module or host attempted to use memory outside the configured bounds.
    Memory(String),
    /// A module returned or supplied an invalid pointer/length pair.
    BadPointer(String),
    /// WebAssembly execution trapped.
    Trap(String),
    /// Host input cannot be represented by the plugin ABI.
    InvalidInput(String),
    /// Module output exceeds a limit or fails the block ABI.
    InvalidOutput(String),
    /// A typed payload is malformed.
    Validation(String),
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compile(msg) => write!(f, "failed to compile module: {msg}"),
            Self::InvalidModule(msg) => write!(f, "invalid plugin module: {msg}"),
            Self::MissingExport(msg) => write!(f, "missing plugin export: {msg}"),
            Self::InvalidSignature(msg) => write!(f, "invalid plugin export signature: {msg}"),
            Self::Instantiate(msg) => write!(f, "failed to instantiate plugin module: {msg}"),
            Self::Start(msg) => write!(f, "plugin start function failed: {msg}"),
            Self::FuelExhausted => write!(f, "plugin exhausted its fuel budget"),
            Self::Memory(msg) => write!(f, "plugin memory limit violated: {msg}"),
            Self::BadPointer(msg) => write!(f, "plugin returned an invalid pointer: {msg}"),
            Self::Trap(msg) => write!(f, "plugin trapped: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid plugin input: {msg}"),
            Self::InvalidOutput(msg) => write!(f, "invalid plugin output: {msg}"),
            Self::Validation(msg) => write!(f, "invalid plugin payload: {msg}"),
        }
    }
}

impl Error for HostError {}

pub(crate) fn validation(message: impl Into<String>) -> HostError {
    HostError::Validation(message.into())
}
