//! Abstract syntax tree, static security/mode validation, and preview-cache
//! purity analysis for the ZoidCraft deterministic expression language.

mod cache_purity;
mod mode_analysis;
mod syntax;
mod validation;
pub use cache_purity::is_cacheable;
pub(crate) use cache_purity::*;
pub(crate) use mode_analysis::*;
pub use mode_analysis::{has_unseeded_zero_arg_random, is_extended};
pub(crate) use syntax::*;
pub use syntax::{
    ArrayElem, ArrayPatternElem, AssignOp, AssignTarget, BinaryOp, CallArg, ChainOp, Expr,
    ForInStmt, ForInit, ForOfStmt, ForStmt, FunctionBody, FunctionDecl, FunctionExpr, Literal,
    LogicalOp, ObjectKey, ObjectPatternProp, ObjectProp, Param, Pattern, Program, Span, Stmt,
    SwitchCase, TemplatePart, TryStmt, UnaryOp, UpdateOp, VarDeclarator, VarKind,
};
pub(crate) use validation::*;
pub use validation::{
    is_expressions_plus_global, is_forbidden_ident, is_vanilla_global, validate_program,
};

use std::collections::BTreeSet;

use crate::{ExprError, ExprMode};

// ---------------------------------------------------------------------------
// Static Preview Cache Purity Analyzer (Spec 03 §6.5)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Extended-Mode & Unseeded-Random Static Classification (Zoidium compiler.js)
// ---------------------------------------------------------------------------
