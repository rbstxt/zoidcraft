//! Clean-room deterministic JS-subset expression compiler & evaluator for
//! ZoidCraft, supporting both Vanilla ClipMaker 3 (`ExprMode::VanillaCm3`)
//! and Zoidium Expressions+ (`ExprMode::ExpressionsPlus`).

#![forbid(unsafe_code)]

pub mod ast;
pub mod builtins;
pub mod eval;
pub mod expresstext;
pub mod lexer;
pub mod parser;

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use serde::{Deserialize, Serialize};

pub use ast::{Program, Span, is_cacheable, is_extended};

/// Expression language compatibility tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ExprMode {
    /// Vanilla CM3 compatibility tier (ES5 subset, `var` only, 17 built-ins,
    /// compile-time free-identifier check).
    VanillaCm3,
    /// Zoidium Expressions+ tier (`let`/`const`, arrow & named functions,
    /// templates, destructuring, optional chaining, scene handles, 5-arg AE
    /// interpolation, `seedRandom`, `wiggle`).
    #[default]
    ExpressionsPlus,
}

/// Deterministic execution configuration and resource limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalConfig {
    pub mode: ExprMode,
    pub max_steps: u64,
    pub max_recursion: usize,
}

impl EvalConfig {
    /// Default execution step budget per evaluation (Spec 03 §6.2).
    pub const DEFAULT_MAX_STEPS: u64 = 10_000_000;
    /// Default nested function call / recursion limit (Spec 03 §6.2).
    pub const DEFAULT_MAX_RECURSION: usize = 256;

    pub const fn vanilla() -> Self {
        Self {
            mode: ExprMode::VanillaCm3,
            max_steps: Self::DEFAULT_MAX_STEPS,
            max_recursion: Self::DEFAULT_MAX_RECURSION,
        }
    }

    pub const fn expressions_plus() -> Self {
        Self {
            mode: ExprMode::ExpressionsPlus,
            max_steps: Self::DEFAULT_MAX_STEPS,
            max_recursion: Self::DEFAULT_MAX_RECURSION,
        }
    }
}

impl Default for EvalConfig {
    fn default() -> Self {
        Self::expressions_plus()
    }
}

/// Errors produced during lexing, parsing, static validation, or evaluation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExprError {
    #[error("syntax error at byte {offset}: {message}")]
    SyntaxError { offset: usize, message: String },
    #[error("forbidden construct in sandboxed expression: {0}")]
    Forbidden(String),
    #[error("unsupported in {mode:?} mode: {feature}")]
    ModeError { mode: ExprMode, feature: String },
    #[error("reference error: '{0}' is not defined")]
    ReferenceError(String),
    #[error("type error: {0}")]
    TypeError(String),
    #[error("range error: {0}")]
    RangeError(String),
    #[error("step limit exceeded ({limit} steps)")]
    StepLimitExceeded { limit: u64 },
    #[error("recursion limit exceeded ({limit} frames)")]
    RecursionLimitExceeded { limit: usize },
    #[error("cyclic property evaluation detected: {0}")]
    CycleDetected(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("runtime error: {0}")]
    RuntimeError(String),
    #[error("uncaught exception: {0}")]
    Thrown(String),
}

/// Public dynamic value exchanged between expressions and the ZoidCraft host.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub enum Value {
    #[default]
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

impl Value {
    pub fn vec2(x: f64, y: f64) -> Self {
        Self::Array(vec![Self::Number(x), Self::Number(y)])
    }

    pub fn vec3(x: f64, y: f64, z: f64) -> Self {
        Self::Array(vec![Self::Number(x), Self::Number(y), Self::Number(z)])
    }

    pub fn vec4(x: f64, y: f64, z: f64, w: f64) -> Self {
        Self::Array(vec![
            Self::Number(x),
            Self::Number(y),
            Self::Number(z),
            Self::Number(w),
        ])
    }

    pub fn from_f64_slice(slice: &[f64]) -> Self {
        Self::Array(slice.iter().copied().map(Self::Number).collect())
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// Returns `Some(Vec<f64>)` when this value is an array consisting solely of numbers.
    pub fn as_f64_vec(&self) -> Option<Vec<f64>> {
        let Self::Array(items) = self else {
            return None;
        };
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            match item {
                Self::Number(n) => out.push(*n),
                _ => return None,
            }
        }
        Some(out)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn is_nullish(&self) -> bool {
        matches!(self, Self::Undefined | Self::Null)
    }

    pub fn to_bool(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Bool(b) => *b,
            Self::Number(n) => *n != 0.0 && !n.is_nan(),
            Self::String(s) => !s.is_empty(),
            Self::Array(_) | Self::Object(_) => true,
        }
    }

    pub fn to_number(&self) -> f64 {
        match self {
            Self::Undefined => f64::NAN,
            Self::Null => 0.0,
            Self::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Number(n) => *n,
            Self::String(s) => {
                let t = s.trim();
                if t.is_empty() {
                    0.0
                } else {
                    t.parse::<f64>().unwrap_or(f64::NAN)
                }
            }
            Self::Array(_) | Self::Object(_) => f64::NAN,
        }
    }

    pub fn to_js_string(&self) -> String {
        match self {
            Self::Undefined => "undefined".to_string(),
            Self::Null => "null".to_string(),
            Self::Bool(b) => b.to_string(),
            Self::Number(n) => builtins::format_js_number(*n),
            Self::String(s) => s.clone(),
            Self::Array(items) => items
                .iter()
                .map(|v| match v {
                    Self::Undefined | Self::Null => String::new(),
                    other => other.to_js_string(),
                })
                .collect::<Vec<_>>()
                .join(","),
            Self::Object(_) => "[object Object]".to_string(),
        }
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Self::Number(v)
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}

impl From<String> for Value {
    fn from(v: String) -> Self {
        Self::String(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Self::String(v.to_string())
    }
}

/// Lookup key by display/storage name or 1-based track index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameOrIndex {
    Name(String),
    Index(i64),
}

/// Opaque host identifier for a property, layer, 3D object, clip, or effect.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HandleId(pub String);

impl HandleId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Typed read-only scene navigation handle exposed to Expressions+.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandleRef {
    Property(HandleId),
    Object(HandleId),
    Layer(HandleId),
    Clip(HandleId),
    Effect(HandleId),
    Sequence,
    Controls,
    /// Timeline marker collection (`marker` / `thisComp.marker`).
    Marker,
}

/// Keyframe metadata returned by `thisProperty.key(i)` and `nearestKey(t)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyframeRecord {
    /// 1-based keyframe index.
    pub index: usize,
    /// Keyframe time in seconds.
    pub time: f64,
    /// Keyframe value.
    pub value: Value,
}

/// Read-only host context supplied to the deterministic expression evaluator.
///
/// All scene navigation, keyframe sampling, sequence controls, and 3D space
/// projection hooks provide sensible defaults so simple hosts or unit tests
/// only need to implement the capabilities they use.
pub trait ExprContext {
    /// Property-local frame (`sequenceFrame - clip.start + motionBlurSubOffset`).
    fn frame(&self) -> f64 {
        0.0
    }

    /// Owning clip's evaluated `time` property in seconds.
    fn time(&self) -> f64 {
        let fps = self.fps();
        if fps > 0.0 { self.frame() / fps } else { 0.0 }
    }

    /// Owning sequence's authored frame rate.
    fn fps(&self) -> f64 {
        30.0
    }

    /// Frame duration in seconds (`1.0 / fps`).
    fn frame_duration(&self) -> f64 {
        let fps = self.fps();
        if fps > 0.0 { 1.0 / fps } else { 1.0 / 30.0 }
    }

    /// Pre-expression keyed/static value of the property being evaluated.
    fn value(&self) -> Value {
        Value::Number(0.0)
    }

    /// Evaluated `customProperties` of the owning object's parent.
    fn properties(&self) -> BTreeMap<String, Value> {
        BTreeMap::new()
    }

    /// Handle ID for `thisProperty`.
    fn this_property_id(&self) -> Option<HandleId> {
        Some(HandleId::new("thisProperty"))
    }

    /// Handle ID for `thisObject`.
    fn this_object_id(&self) -> Option<HandleId> {
        None
    }

    /// Handle ID for `thisLayer`.
    fn this_layer_id(&self) -> Option<HandleId> {
        None
    }

    /// Handle ID for `thisClip`.
    fn this_clip_id(&self) -> Option<HandleId> {
        None
    }

    /// Handle ID for `thisSequence` / `thisComp` (optional; allows `.name`, `.parent`,
    /// and `.property()` dispatch against the owning sequence).
    fn this_sequence_id(&self) -> Option<HandleId> {
        None
    }

    /// Dot-joined property address string used to seed `wiggle()` (matches Zoidium
    /// `property.getAddress().join(".")`, defaulting to `"0"` when `None`).
    fn property_address(&self) -> Option<String> {
        None
    }

    /// Local frame coordinate for a referenced property handle (used to evaluate
    /// `velocity`/`speed` at the property's own clip-local frame).
    fn property_local_frame(&self, _id: &HandleId) -> Option<f64> {
        None
    }

    /// Cycle-detection entry hook invoked before evaluating a referenced property.
    /// Hosts can track an active property stack and return `Err(ExprError::CycleDetected(...))`.
    fn enter_property(&self, _id: &HandleId) -> Result<(), ExprError> {
        Ok(())
    }

    /// Cycle-detection exit hook paired with [`Self::enter_property`].
    fn exit_property(&self, _id: &HandleId) {}

    /// Display name of a scene/layer/object/effect/property handle.
    fn handle_name(&self, _id: &HandleId) -> Option<String> {
        None
    }

    /// Resolves the `levels`-th ancestor handle (`levels >= 1`).
    fn parent_of(&self, _id: &HandleId, _levels: usize) -> Result<Option<HandleRef>, ExprError> {
        Ok(None)
    }

    /// Reads a property's current value (for `thisProperty`, returns pre-expression `value`).
    fn property_value(&self, id: &HandleId) -> Result<Value, ExprError> {
        if self.this_property_id().as_ref() == Some(id) {
            Ok(self.value())
        } else {
            Err(ExprError::NotFound(format!("property '{}'", id.as_str())))
        }
    }

    /// Samples a property at `seconds` (on `thisProperty`, samples raw keyframes
    /// without recursing into the expression).
    fn property_value_at_time(&self, id: &HandleId, _seconds: f64) -> Result<Value, ExprError> {
        self.property_value(id)
    }

    /// Symmetric finite-difference velocity `(valueAtTime(t + 0.01) - valueAtTime(t - 0.01)) / 0.02`
    /// matching Zoidium `plugins/expressions-plus/api.js:118-121`.
    fn property_velocity(&self, id: &HandleId, at_time: f64) -> Result<Value, ExprError> {
        let dt = 0.01;
        let v_plus = self.property_value_at_time(id, at_time + dt)?;
        let v_minus = self.property_value_at_time(id, at_time - dt)?;
        let inv_2dt = 1.0 / (2.0 * dt);
        match (&v_plus, &v_minus) {
            (Value::Number(a), Value::Number(b)) => Ok(Value::Number((a - b) * inv_2dt)),
            (Value::Array(a), Value::Array(b)) => {
                let len = a.len().max(b.len());
                let mut out = Vec::with_capacity(len);
                for i in 0..len {
                    let va = a.get(i).and_then(Value::as_f64).unwrap_or(0.0);
                    let vb = b.get(i).and_then(Value::as_f64).unwrap_or(0.0);
                    out.push(Value::Number((va - vb) * inv_2dt));
                }
                Ok(Value::Array(out))
            }
            _ => Ok(Value::Number(0.0)),
        }
    }

    /// Speed magnitude: `abs(velocity)` for scalars or Euclidean length for vectors.
    fn property_speed(&self, id: &HandleId, at_time: f64) -> Result<f64, ExprError> {
        let vel = self.property_velocity(id, at_time)?;
        match vel {
            Value::Number(n) => Ok(n.abs()),
            Value::Array(items) => {
                let sum_sq: f64 = items
                    .iter()
                    .map(|v| {
                        let x = v.as_f64().unwrap_or(0.0);
                        x * x
                    })
                    .sum();
                Ok(sum_sq.sqrt())
            }
            _ => Ok(0.0),
        }
    }

    /// Number of keyframes on the referenced property.
    fn property_num_keys(&self, _id: &HandleId) -> usize {
        0
    }

    /// Returns the 1-based keyframe record on the referenced property.
    fn property_key(
        &self,
        id: &HandleId,
        index_1based: usize,
    ) -> Result<KeyframeRecord, ExprError> {
        Err(ExprError::RangeError(format!(
            "keyframe index {index_1based} out of range on property '{}'",
            id.as_str()
        )))
    }

    /// Returns the keyframe closest in time to `seconds`.
    fn property_nearest_key(
        &self,
        id: &HandleId,
        seconds: f64,
    ) -> Result<KeyframeRecord, ExprError> {
        let count = self.property_num_keys(id);
        if count == 0 {
            return Err(ExprError::RangeError(format!(
                "property '{}' has no keyframes",
                id.as_str()
            )));
        }
        if count == 1 || seconds.is_nan() {
            return self.property_key(id, 1);
        }
        // Binary search over 1..=count for the first keyframe with `time >= seconds`.
        let mut lo = 1usize;
        let mut hi = count;
        let mut cached_hi: Option<(usize, KeyframeRecord)> = None;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let rec = self.property_key(id, mid)?;
            if rec.time < seconds {
                lo = mid + 1;
            } else {
                hi = mid;
                cached_hi = Some((mid, rec));
            }
        }
        let right = match cached_hi {
            Some((idx, rec)) if idx == lo => rec,
            _ => self.property_key(id, lo)?,
        };
        if lo == 1 {
            return Ok(right);
        }
        let left = self.property_key(id, lo - 1)?;
        let left_dist = (left.time - seconds).abs();
        let right_dist = (right.time - seconds).abs();
        if left_dist <= right_dist {
            Ok(left)
        } else {
            Ok(right)
        }
    }

    /// Looks up an active video layer by name or 1-based track index.
    fn layer(&self, query: &NameOrIndex) -> Result<HandleId, ExprError> {
        Err(ExprError::NotFound(format!("layer {query:?}")))
    }

    /// Looks up an effect on `owner` (or `thisLayer` when `owner` is `None`).
    fn effect(&self, _owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
        Err(ExprError::NotFound(format!("effect '{name}'")))
    }

    /// Looks up a parameter property on an effect handle.
    fn effect_param(&self, effect_id: &HandleId, param: &str) -> Result<HandleId, ExprError> {
        Err(ExprError::NotFound(format!(
            "effect '{}'.param('{param}')",
            effect_id.as_str()
        )))
    }

    /// Looks up a child 3D object by name under `owner` (or current scene/group).
    fn object(&self, _owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
        Err(ExprError::NotFound(format!("object '{name}'")))
    }

    /// Looks up a child content item by name under `owner` (`handle.content(name)`).
    fn content(&self, _owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
        Err(ExprError::NotFound(format!("content '{name}'")))
    }

    /// Looks up a property on the owning sequence (`thisComp.property("Resolution")`).
    fn sequence_property(&self, name: &str) -> Result<HandleId, ExprError> {
        let seq_id = self.this_sequence_id();
        self.property(seq_id.as_ref(), name)
    }

    /// Looks up a property by storage key, display name, or custom property name.
    fn property(&self, _owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
        Err(ExprError::NotFound(format!("property '{name}'")))
    }

    /// Path lookup (`/Layer/Obj/Prop`, `./Prop`, `../Prop`).
    fn prop(&self, path: &str) -> Result<HandleId, ExprError> {
        Err(ExprError::NotFound(format!("prop('{path}')")))
    }

    /// Sequence control lookup (`control(name [, stableId])` or `controls.<Name>`).
    fn control(&self, name: &str, _stable_id: Option<&str>) -> Result<Value, ExprError> {
        Err(ExprError::NotFound(format!("control '{name}'")))
    }

    /// Timeline markers as `(time_seconds, comment)` pairs. Hosts should return them in
    /// deterministic timeline order; the evaluator sorts a copy before key lookup.
    fn sequence_markers(&self) -> Vec<(f64, String)> {
        Vec::new()
    }

    /// Transforms a local 3D point into world space.
    fn to_world(&self, _owner: Option<&HandleId>, local: [f64; 3]) -> Result<[f64; 3], ExprError> {
        Ok(local)
    }

    /// Transforms a world 3D point into local space.
    #[allow(clippy::wrong_self_convention)]
    fn from_world(
        &self,
        _owner: Option<&HandleId>,
        world: [f64; 3],
    ) -> Result<[f64; 3], ExprError> {
        Ok(world)
    }

    /// Returns the 3D object's world-space position.
    fn world_position(&self, _owner: Option<&HandleId>) -> Result<[f64; 3], ExprError> {
        Ok([0.0, 0.0, 0.0])
    }

    /// Returns the 3D object's world-space `XYZ` Euler rotation in radians.
    fn world_rotation(&self, _owner: Option<&HandleId>) -> Result<[f64; 3], ExprError> {
        Ok([0.0, 0.0, 0.0])
    }

    /// Projects a local 3D point to composition pixels `[x, y, depth]` (`depth` in `[-1, +1]`).
    fn to_screen(
        &self,
        _owner: Option<&HandleId>,
        _local: [f64; 3],
    ) -> Result<[f64; 3], ExprError> {
        Err(ExprError::RuntimeError(
            "toScreen() requires an active 3D scene camera".to_string(),
        ))
    }

    /// Unprojects `[x, y, depth]` back into local 3D space.
    #[allow(clippy::wrong_self_convention)]
    fn from_screen(
        &self,
        _owner: Option<&HandleId>,
        _screen: [f64; 3],
    ) -> Result<[f64; 3], ExprError> {
        Err(ExprError::RuntimeError(
            "fromScreen() requires an active 3D scene camera".to_string(),
        ))
    }

    /// Samples overall audio amplitude/energy at `seconds`.
    /// Defaults to `0.0` when no audio analysis track is attached.
    fn audio_level(&self, _seconds: f64) -> f64 {
        0.0
    }

    /// Samples frequency-band audio energy at `seconds` for a named band
    /// (e.g. `"bass"`, `"mid"`, `"high"`, `"all"`) or numeric frequency / band index.
    /// Defaults to `0.0` when no audio spectrum analysis is attached.
    fn audio_band(&self, _band_or_freq: &Value, _seconds: f64) -> f64 {
        0.0
    }
}

/// Simple standalone [`ExprContext`] for basic evaluations and tests.
#[derive(Debug, Clone)]
pub struct BasicContext {
    pub frame: f64,
    pub time: Option<f64>,
    pub fps: f64,
    pub value: Value,
    pub properties: BTreeMap<String, Value>,
    pub audio_level: f64,
    pub audio_bands: BTreeMap<String, f64>,
}

impl Default for BasicContext {
    fn default() -> Self {
        Self {
            frame: 0.0,
            time: None,
            fps: 30.0,
            value: Value::Number(0.0),
            properties: BTreeMap::new(),
            audio_level: 0.0,
            audio_bands: BTreeMap::new(),
        }
    }
}

impl ExprContext for BasicContext {
    fn frame(&self) -> f64 {
        self.frame
    }

    fn time(&self) -> f64 {
        self.time.unwrap_or_else(|| {
            if self.fps > 0.0 {
                self.frame / self.fps
            } else {
                0.0
            }
        })
    }

    fn fps(&self) -> f64 {
        self.fps
    }

    fn value(&self) -> Value {
        self.value.clone()
    }

    fn properties(&self) -> BTreeMap<String, Value> {
        self.properties.clone()
    }

    fn audio_level(&self, _seconds: f64) -> f64 {
        self.audio_level
    }

    fn audio_band(&self, band_or_freq: &Value, _seconds: f64) -> f64 {
        let key = band_or_freq.to_js_string();
        if let Some(&v) = self.audio_bands.get(&key) {
            return v;
        }
        let lower = key.to_ascii_lowercase();
        if let Some(&v) = self.audio_bands.get(&lower) {
            return v;
        }
        if lower == "all" {
            self.audio_level
        } else {
            0.0
        }
    }
}

/// Result of safe evaluation with automatic fallback to `ctx.value()` on error.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalOutcome {
    pub value: Value,
    pub error: Option<ExprError>,
}

/// Pre-parsed and statically validated expression ready for repeated evaluation.
#[derive(Debug, Clone)]
pub struct CompiledExpr {
    program: Program,
    mode: ExprMode,
    cacheable: bool,
    extended: bool,
    unseeded_zero_arg_random: bool,
}

impl CompiledExpr {
    /// Parses, validates, and analyzes `source` in the specified [`ExprMode`].
    pub fn compile(source: &str, mode: ExprMode) -> Result<Self, ExprError> {
        let program = parser::parse_source(source, mode)?;
        let cacheable = ast::is_cacheable(&program);
        let extended = ast::is_extended(&program);
        let unseeded_zero_arg_random = ast::has_unseeded_zero_arg_random(&program);
        Ok(Self {
            program,
            mode,
            cacheable,
            extended,
            unseeded_zero_arg_random,
        })
    }

    pub fn program(&self) -> &Program {
        &self.program
    }

    pub fn mode(&self) -> ExprMode {
        self.mode
    }

    /// Returns `true` when the expression is statically cacheable for finished-frame previews.
    pub fn is_cacheable(&self) -> bool {
        self.cacheable
    }

    /// Returns `true` when the expression uses Expressions+ syntax or API features.
    pub fn is_extended(&self) -> bool {
        self.extended
    }

    /// Evaluates this compiled expression against `ctx` and `config`.
    pub fn evaluate(&self, ctx: &dyn ExprContext, config: &EvalConfig) -> Result<Value, ExprError> {
        let effective = EvalConfig {
            mode: self.mode,
            ..*config
        };
        eval::evaluate_program_with_extended(&self.program, ctx, &effective, self.extended)
    }

    /// Evaluates this compiled expression, falling back to `ctx.value()` on error
    /// or unusable non-finite numeric result while preserving the diagnostic [`ExprError`]
    /// (matching Zoidium `plugins/expressions-plus/engine.js:51-56`).
    pub fn evaluate_with_fallback(
        &self,
        ctx: &dyn ExprContext,
        config: &EvalConfig,
    ) -> EvalOutcome {
        match self.evaluate(ctx, config) {
            Ok(value) => {
                if !value.to_number().is_finite() {
                    let base = ctx.value();
                    if matches!(base, Value::Number(_)) {
                        let msg = if self.unseeded_zero_arg_random {
                            "random() needs a seed. Use random(frame), or call seedRandom(1) first."
                                .to_string()
                        } else {
                            "The result is not a finite number.".to_string()
                        };
                        return EvalOutcome {
                            value: base,
                            error: Some(ExprError::RuntimeError(msg)),
                        };
                    }
                }
                EvalOutcome { value, error: None }
            }
            Err(err) => EvalOutcome {
                value: ctx.value(),
                error: Some(err),
            },
        }
    }
}

const EXPR_CACHE_CAP: usize = 512;

struct ExprCacheEntry {
    mode: ExprMode,
    source: String,
    compiled: Rc<CompiledExpr>,
}

#[derive(Default)]
struct ExprCache {
    buckets: HashMap<u64, Vec<ExprCacheEntry>>,
    order: VecDeque<u64>,
    len: usize,
}

impl ExprCache {
    fn key_hash(mode: ExprMode, source: &str) -> u64 {
        let mut hasher = DefaultHasher::new();
        mode.hash(&mut hasher);
        source.hash(&mut hasher);
        hasher.finish()
    }

    fn get(&self, mode: ExprMode, source: &str) -> Option<Rc<CompiledExpr>> {
        let hash = Self::key_hash(mode, source);
        let bucket = self.buckets.get(&hash)?;
        bucket
            .iter()
            .find(|entry| entry.mode == mode && entry.source == source)
            .map(|entry| Rc::clone(&entry.compiled))
    }

    fn insert(&mut self, mode: ExprMode, source: &str, compiled: Rc<CompiledExpr>) {
        let hash = Self::key_hash(mode, source);
        if let Some(bucket) = self.buckets.get(&hash)
            && bucket
                .iter()
                .any(|entry| entry.mode == mode && entry.source == source)
        {
            return;
        }
        if self.len >= EXPR_CACHE_CAP
            && let Some(old_hash) = self.order.pop_front()
            && let Some(bucket) = self.buckets.get_mut(&old_hash)
            && !bucket.is_empty()
        {
            bucket.remove(0);
            if bucket.is_empty() {
                self.buckets.remove(&old_hash);
            }
            self.len -= 1;
        }
        self.buckets.entry(hash).or_default().push(ExprCacheEntry {
            mode,
            source: source.to_owned(),
            compiled,
        });
        self.order.push_back(hash);
        self.len += 1;
    }
}

thread_local! {
    static EXPR_CACHE: RefCell<ExprCache> = RefCell::new(ExprCache::default());
}

fn compile_cached(source: &str, mode: ExprMode) -> Result<Rc<CompiledExpr>, ExprError> {
    if let Some(hit) = EXPR_CACHE.with(|cache| cache.borrow().get(mode, source)) {
        return Ok(hit);
    }
    let compiled = Rc::new(CompiledExpr::compile(source, mode)?);
    EXPR_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .insert(mode, source, Rc::clone(&compiled));
    });
    Ok(compiled)
}

/// Compiles an expression string in the given [`ExprMode`].
pub fn compile(source: &str, mode: ExprMode) -> Result<CompiledExpr, ExprError> {
    CompiledExpr::compile(source, mode)
}

/// Compiles and evaluates an expression string in a single step.
pub fn eval(source: &str, ctx: &dyn ExprContext, config: &EvalConfig) -> Result<Value, ExprError> {
    let compiled = compile_cached(source, config.mode)?;
    compiled.evaluate(ctx, config)
}

/// Compiles and evaluates an expression string, falling back to `ctx.value()` on
/// any syntax, validation, or runtime error (Spec 03 §6.2).
pub fn eval_with_fallback(source: &str, ctx: &dyn ExprContext, config: &EvalConfig) -> EvalOutcome {
    match compile_cached(source, config.mode) {
        Ok(compiled) => compiled.evaluate_with_fallback(ctx, config),
        Err(err) => EvalOutcome {
            value: ctx.value(),
            error: Some(err),
        },
    }
}

// ---------------------------------------------------------------------------
// Comprehensive Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests;
