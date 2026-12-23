//! Effect registry, shader, uniform-layout, and GPU parity regression tests.

use std::collections::BTreeSet;
use std::mem::{align_of, offset_of};

use super::*;

mod native_fx_gpu;
mod overlay_gpu;
mod parity;
mod registry;
mod regression_gpu;
mod validation;
