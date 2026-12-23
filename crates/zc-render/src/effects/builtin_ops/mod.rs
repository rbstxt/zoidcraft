//! Lazily-compiled pipeline registry plus the built-in multi-pass CM3 effect runners.

use super::*;

mod blur_ops;
mod glow_ops;
mod pass_utils;
mod registry_core;
mod scratch_pool;
mod sglow;
mod temporal_ops;

pub(crate) use pass_utils::*;
pub use registry_core::*;
pub(crate) use scratch_pool::*;
