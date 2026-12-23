mod compatibility_tests;
mod expresstext_tests;
mod interpolation_tests;
mod language_tests;
mod random_motion_tests;
mod scene_context_tests;
pub(crate) use compatibility_tests::*;
pub(crate) use expresstext_tests::*;
pub(crate) use interpolation_tests::*;
pub(crate) use language_tests::*;
pub(crate) use random_motion_tests::*;
pub(crate) use scene_context_tests::*;

use super::*;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

fn assert_near(actual: f64, expected: f64, eps: f64) {
    assert!(
        (actual - expected).abs() <= eps,
        "expected {expected} ± {eps}, got {actual}"
    );
}

fn eval_plus(src: &str) -> Value {
    let ctx = BasicContext::default();
    eval(src, &ctx, &EvalConfig::expressions_plus()).expect("expression should succeed")
}

fn eval_vanilla(src: &str) -> Value {
    let ctx = BasicContext::default();
    eval(src, &ctx, &EvalConfig::vanilla()).expect("vanilla expression should succeed")
}
