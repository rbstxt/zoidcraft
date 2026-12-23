use super::*;

/// Identifiers strictly forbidden in ALL modes to guarantee determinism and
/// sandbox isolation (never leak host state, wall clock, or non-deterministic RNG).
pub fn is_forbidden_ident(name: &str) -> bool {
    matches!(
        name,
        "class"
            | "import"
            | "export"
            | "async"
            | "await"
            | "yield"
            | "with"
            | "debugger"
            | "this"
            | "super"
            | "eval"
            | "Function"
            | "window"
            | "globalThis"
            | "document"
            | "Date"
            | "global"
            | "process"
            | "require"
            | "fetch"
            | "XMLHttpRequest"
            | "WebSocket"
            | "localStorage"
            | "sessionStorage"
            | "navigator"
            | "location"
            | "performance"
            | "setTimeout"
            | "setInterval"
            | "Promise"
            | "Proxy"
            | "Reflect"
    )
}

/// Built-in globals exposed in Vanilla CM3 mode.
pub fn is_vanilla_global(name: &str) -> bool {
    matches!(
        name,
        // Context globals (Zoidium CM3 `PZ.expression.parse`: frame, time, methods, properties)
        "frame"
            | "time"
            | "methods"
            | "properties"
            | "Math"
            // Standard ES primitives / helpers
            | "Infinity"
            | "NaN"
            | "undefined"
            | "isNaN"
            | "isFinite"
            | "parseInt"
            | "parseFloat"
            // Math constants exposed at top level per CM3
            | "E"
            | "LN2"
            | "LN10"
            | "LOG2E"
            | "LOG10E"
            | "PI"
            | "SQRT1_2"
            | "SQRT2"
            // Math functions exposed at top level per CM3 (Math.random is excluded)
            | "abs"
            | "acos"
            | "acosh"
            | "asin"
            | "asinh"
            | "atan"
            | "atan2"
            | "atanh"
            | "cbrt"
            | "ceil"
            | "clz32"
            | "cos"
            | "cosh"
            | "exp"
            | "expm1"
            | "floor"
            | "fround"
            | "hypot"
            | "imul"
            | "log"
            | "log1p"
            | "log2"
            | "log10"
            | "max"
            | "min"
            | "pow"
            | "round"
            | "sign"
            | "sin"
            | "sinh"
            | "sqrt"
            | "tan"
            | "tanh"
            | "trunc"
            // Exact 17 Vanilla CM3 built-in functions
            | "add"
            | "sub"
            | "mul"
            | "div"
            | "clamp"
            | "dot"
            | "cross"
            | "normalize"
            | "length"
            | "wave"
            | "lerp"
            | "linear"
            | "catmullRom"
            | "ease"
            | "random"
            | "gaussRandom"
            | "shake"
    )
}

/// Built-in globals exposed in Expressions+ mode. This is the union of the Vanilla CM3
/// surface, Zoidium's documented API/PURE_NAMES, and the AE-compatible deterministic
/// helpers implemented by `zc-expr`. Unknown free identifiers are compile-time errors.
pub fn is_expressions_plus_global(name: &str) -> bool {
    is_vanilla_global(name)
        || matches!(
            name,
            "fps"
                | "value"
                | "frameDuration"
                | "thisProperty"
                | "thisObject"
                | "thisLayer"
                | "thisClip"
                | "thisSequence"
                | "thisComp"
                | "controls"
                | "Array"
                | "Number"
                | "String"
                | "Boolean"
                | "Object"
                | "JSON"
                | "easeIn"
                | "easeOut"
                | "degreesToRadians"
                | "radiansToDegrees"
                | "lookAt"
                | "seedRandom"
                | "wiggle"
                | "valueAtTime"
                | "velocityAtTime"
                | "speedAtTime"
                | "velocity"
                | "speed"
                | "numKeys"
                | "key"
                | "nearestKey"
                | "loopIn"
                | "loopOut"
                | "smooth"
                | "posterizeTime"
                | "noise"
                | "marker"
                | "hexToRgb"
                | "rgbToHsl"
                | "hslToRgb"
                | "layer"
                | "effect"
                | "object"
                | "property"
                | "prop"
                | "control"
                | "toWorld"
                | "fromWorld"
                | "toComp"
                | "fromComp"
                | "worldPosition"
                | "worldRotation"
                | "toScreen"
                | "fromScreen"
                | "focusDistanceTo"
                | "audio"
                | "audioLevel"
        )
}

pub(crate) fn is_known_global(name: &str, mode: ExprMode) -> bool {
    match mode {
        ExprMode::VanillaCm3 => is_vanilla_global(name),
        ExprMode::ExpressionsPlus => is_expressions_plus_global(name),
    }
}

pub(crate) const MAX_VALIDATION_DEPTH: usize = 256;

/// Validates security invariants and mode-specific static rules on a parsed AST.
pub fn validate_program(program: &Program, mode: ExprMode) -> Result<(), ExprError> {
    let mut declared = BTreeSet::new();
    collect_hoisted_decls(&program.body, &mut declared, 0)?;
    for stmt in &program.body {
        validate_stmt(stmt, mode, &declared, false, false, 0)?;
    }
    Ok(())
}

pub(crate) fn check_validation_depth(depth: usize) -> Result<usize, ExprError> {
    let next = depth + 1;
    if next > MAX_VALIDATION_DEPTH {
        return Err(ExprError::RecursionLimitExceeded {
            limit: MAX_VALIDATION_DEPTH,
        });
    }
    Ok(next)
}

pub(crate) fn collect_hoisted_decls(
    stmts: &[Stmt],
    out: &mut BTreeSet<String>,
    depth: usize,
) -> Result<(), ExprError> {
    let next = check_validation_depth(depth)?;
    for stmt in stmts {
        match stmt {
            Stmt::VarDecl { decls, .. } => {
                for d in decls {
                    collect_pattern_names(&d.pattern, out, next)?;
                }
            }
            Stmt::FunctionDecl(f) => {
                out.insert(f.name.clone());
            }
            Stmt::Block(inner) => collect_hoisted_decls(inner, out, next)?,
            Stmt::If {
                consequent,
                alternate,
                ..
            } => {
                collect_hoisted_decls(std::slice::from_ref(consequent.as_ref()), out, next)?;
                if let Some(alt) = alternate {
                    collect_hoisted_decls(std::slice::from_ref(alt.as_ref()), out, next)?;
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => {
                collect_hoisted_decls(std::slice::from_ref(body.as_ref()), out, next)?;
            }
            Stmt::For(f) => {
                if let Some(ForInit::VarDecl { decls, .. }) = &f.init {
                    for d in decls {
                        collect_pattern_names(&d.pattern, out, next)?;
                    }
                }
                collect_hoisted_decls(std::slice::from_ref(&f.body), out, next)?;
            }
            Stmt::ForOf(f) => {
                if f.kind.is_some() {
                    collect_pattern_names(&f.target, out, next)?;
                }
                collect_hoisted_decls(std::slice::from_ref(&f.body), out, next)?;
            }
            Stmt::ForIn(f) => {
                if f.kind.is_some() {
                    collect_pattern_names(&f.target, out, next)?;
                }
                collect_hoisted_decls(std::slice::from_ref(&f.body), out, next)?;
            }
            Stmt::Switch { cases, .. } => {
                for c in cases {
                    collect_hoisted_decls(&c.consequent, out, next)?;
                }
            }
            Stmt::Try(t) => {
                collect_hoisted_decls(&t.block, out, next)?;
                if let Some(cb) = &t.catch_body {
                    collect_hoisted_decls(cb, out, next)?;
                }
                if let Some(fb) = &t.finally_body {
                    collect_hoisted_decls(fb, out, next)?;
                }
            }
            Stmt::Empty
            | Stmt::Expr(_)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::Return(_)
            | Stmt::Throw(_) => {}
        }
    }
    Ok(())
}

pub(crate) fn collect_pattern_names(
    pattern: &Pattern,
    out: &mut BTreeSet<String>,
    depth: usize,
) -> Result<(), ExprError> {
    let next = check_validation_depth(depth)?;
    match pattern {
        Pattern::Ident(name) => {
            out.insert(name.clone());
        }
        Pattern::Array(elems) => {
            for elem in elems {
                match elem {
                    ArrayPatternElem::Hole => {}
                    ArrayPatternElem::Binding { pattern, .. } => {
                        collect_pattern_names(pattern, out, next)?;
                    }
                    ArrayPatternElem::Rest(name) => {
                        out.insert(name.clone());
                    }
                }
            }
        }
        Pattern::Object(props) => {
            for prop in props {
                match prop {
                    ObjectPatternProp::Prop { pattern, .. } => {
                        collect_pattern_names(pattern, out, next)?;
                    }
                    ObjectPatternProp::Rest(name) => {
                        out.insert(name.clone());
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn validate_pattern(
    pattern: &Pattern,
    mode: ExprMode,
    locals: &BTreeSet<String>,
    depth: usize,
) -> Result<(), ExprError> {
    let next = check_validation_depth(depth)?;
    match pattern {
        Pattern::Ident(name) => {
            if is_forbidden_ident(name) {
                return Err(ExprError::Forbidden(name.clone()));
            }
            Ok(())
        }
        Pattern::Array(elems) => {
            for elem in elems {
                match elem {
                    ArrayPatternElem::Hole => {}
                    ArrayPatternElem::Binding { pattern, default } => {
                        validate_pattern(pattern, mode, locals, next)?;
                        if let Some(d) = default {
                            validate_expr(d, mode, locals, next)?;
                        }
                    }
                    ArrayPatternElem::Rest(name) => {
                        if is_forbidden_ident(name) {
                            return Err(ExprError::Forbidden(name.clone()));
                        }
                    }
                }
            }
            Ok(())
        }
        Pattern::Object(props) => {
            for prop in props {
                match prop {
                    ObjectPatternProp::Prop {
                        pattern, default, ..
                    } => {
                        validate_pattern(pattern, mode, locals, next)?;
                        if let Some(d) = default {
                            validate_expr(d, mode, locals, next)?;
                        }
                    }
                    ObjectPatternProp::Rest(name) => {
                        if is_forbidden_ident(name) {
                            return Err(ExprError::Forbidden(name.clone()));
                        }
                    }
                }
            }
            Ok(())
        }
    }
}

pub(crate) fn validate_stmt(
    stmt: &Stmt,
    mode: ExprMode,
    locals: &BTreeSet<String>,
    in_loop: bool,
    in_switch: bool,
    depth: usize,
) -> Result<(), ExprError> {
    let next = check_validation_depth(depth)?;
    match stmt {
        Stmt::Empty => Ok(()),
        Stmt::Expr(e) => validate_expr(e, mode, locals, next),
        Stmt::Block(stmts) => {
            for s in stmts {
                validate_stmt(s, mode, locals, in_loop, in_switch, next)?;
            }
            Ok(())
        }
        Stmt::VarDecl { decls, .. } => {
            for d in decls {
                validate_pattern(&d.pattern, mode, locals, next)?;
                if let Some(init) = &d.init {
                    validate_expr(init, mode, locals, next)?;
                }
            }
            Ok(())
        }
        Stmt::FunctionDecl(f) => {
            if is_forbidden_ident(&f.name) {
                return Err(ExprError::Forbidden(f.name.clone()));
            }
            let mut inner_locals = locals.clone();
            inner_locals.insert(f.name.clone());
            for p in &f.params {
                validate_pattern(&p.pattern, mode, &inner_locals, next)?;
                collect_pattern_names(&p.pattern, &mut inner_locals, next)?;
                if let Some(d) = &p.default {
                    validate_expr(d, mode, &inner_locals, next)?;
                }
            }
            collect_hoisted_decls(&f.body, &mut inner_locals, next)?;
            for s in &f.body {
                validate_stmt(s, mode, &inner_locals, false, false, next)?;
            }
            Ok(())
        }
        Stmt::If {
            test,
            consequent,
            alternate,
        } => {
            validate_expr(test, mode, locals, next)?;
            validate_stmt(consequent, mode, locals, in_loop, in_switch, next)?;
            if let Some(alt) = alternate {
                validate_stmt(alt, mode, locals, in_loop, in_switch, next)?;
            }
            Ok(())
        }
        Stmt::While { test, body } => {
            validate_expr(test, mode, locals, next)?;
            validate_stmt(body, mode, locals, true, in_switch, next)
        }
        Stmt::DoWhile { body, test } => {
            validate_stmt(body, mode, locals, true, in_switch, next)?;
            validate_expr(test, mode, locals, next)
        }
        Stmt::For(f) => {
            if let Some(init) = &f.init {
                match init {
                    ForInit::VarDecl { decls, .. } => {
                        for d in decls {
                            validate_pattern(&d.pattern, mode, locals, next)?;
                            if let Some(init_e) = &d.init {
                                validate_expr(init_e, mode, locals, next)?;
                            }
                        }
                    }
                    ForInit::Expr(e) => validate_expr(e, mode, locals, next)?,
                }
            }
            if let Some(t) = &f.test {
                validate_expr(t, mode, locals, next)?;
            }
            if let Some(u) = &f.update {
                validate_expr(u, mode, locals, next)?;
            }
            validate_stmt(&f.body, mode, locals, true, in_switch, next)
        }
        Stmt::ForOf(f) => {
            if f.kind.is_none()
                && let Pattern::Ident(name) = &f.target
                && !locals.contains(name)
                && !is_known_global(name, mode)
            {
                return Err(ExprError::ReferenceError(name.clone()));
            }
            validate_pattern(&f.target, mode, locals, next)?;
            validate_expr(&f.iterable, mode, locals, next)?;
            validate_stmt(&f.body, mode, locals, true, in_switch, next)
        }
        Stmt::ForIn(f) => {
            if f.kind.is_none()
                && let Pattern::Ident(name) = &f.target
                && !locals.contains(name)
                && !is_known_global(name, mode)
            {
                return Err(ExprError::ReferenceError(name.clone()));
            }
            validate_pattern(&f.target, mode, locals, next)?;
            validate_expr(&f.object, mode, locals, next)?;
            validate_stmt(&f.body, mode, locals, true, in_switch, next)
        }
        Stmt::Switch {
            discriminant,
            cases,
        } => {
            validate_expr(discriminant, mode, locals, next)?;
            for c in cases {
                if let Some(t) = &c.test {
                    validate_expr(t, mode, locals, next)?;
                }
                for s in &c.consequent {
                    validate_stmt(s, mode, locals, in_loop, true, next)?;
                }
            }
            Ok(())
        }
        Stmt::Break => {
            if !in_loop && !in_switch {
                return Err(ExprError::SyntaxError {
                    offset: 0,
                    message: "'break' statement outside of loop or switch".to_string(),
                });
            }
            Ok(())
        }
        Stmt::Continue => {
            if !in_loop {
                return Err(ExprError::SyntaxError {
                    offset: 0,
                    message: "'continue' statement outside of loop".to_string(),
                });
            }
            Ok(())
        }
        Stmt::Return(opt) => {
            if let Some(e) = opt {
                validate_expr(e, mode, locals, next)?;
            }
            Ok(())
        }
        Stmt::Throw(e) => validate_expr(e, mode, locals, next),
        Stmt::Try(t) => {
            for s in &t.block {
                validate_stmt(s, mode, locals, in_loop, in_switch, next)?;
            }
            if let Some(cb) = &t.catch_body {
                let mut catch_locals = locals.clone();
                if let Some(p) = &t.catch_param {
                    validate_pattern(p, mode, &catch_locals, next)?;
                    collect_pattern_names(p, &mut catch_locals, next)?;
                }
                for s in cb {
                    validate_stmt(s, mode, &catch_locals, in_loop, in_switch, next)?;
                }
            }
            if let Some(fb) = &t.finally_body {
                for s in fb {
                    validate_stmt(s, mode, locals, in_loop, in_switch, next)?;
                }
            }
            Ok(())
        }
    }
}

pub(crate) fn validate_target(
    target: &AssignTarget,
    mode: ExprMode,
    locals: &BTreeSet<String>,
    depth: usize,
) -> Result<(), ExprError> {
    let next = check_validation_depth(depth)?;
    match target {
        AssignTarget::Ident(name) => {
            if is_forbidden_ident(name) {
                return Err(ExprError::Forbidden(name.clone()));
            }
            if !locals.contains(name) && !is_known_global(name, mode) {
                return Err(ExprError::ReferenceError(name.clone()));
            }
            Ok(())
        }
        AssignTarget::Member { object, prop } => {
            if matches!(object, Expr::Ident(n) if n == "Math") && prop == "random" {
                return Err(ExprError::Forbidden("Math.random".to_string()));
            }
            validate_expr(object, mode, locals, next)
        }
        AssignTarget::Index { object, index } => {
            if matches!(object, Expr::Ident(n) if n == "Math")
                && matches!(index, Expr::Literal(Literal::String(s)) if s == "random")
            {
                return Err(ExprError::Forbidden("Math.random".to_string()));
            }
            validate_expr(object, mode, locals, next)?;
            validate_expr(index, mode, locals, next)
        }
    }
}

pub(crate) fn validate_expr(
    expr: &Expr,
    mode: ExprMode,
    locals: &BTreeSet<String>,
    depth: usize,
) -> Result<(), ExprError> {
    let next = check_validation_depth(depth)?;
    match expr {
        Expr::Literal(_) => Ok(()),
        Expr::Ident(name) => {
            if is_forbidden_ident(name) {
                return Err(ExprError::Forbidden(name.clone()));
            }
            if !locals.contains(name) && !is_known_global(name, mode) {
                return Err(ExprError::ReferenceError(name.clone()));
            }
            Ok(())
        }
        Expr::Template(parts) => {
            for p in parts {
                if let TemplatePart::Expr(e) = p {
                    validate_expr(e, mode, locals, next)?;
                }
            }
            Ok(())
        }
        Expr::Array(elems) => {
            for elem in elems {
                match elem {
                    ArrayElem::Expr(e) | ArrayElem::Spread(e) => {
                        validate_expr(e, mode, locals, next)?;
                    }
                }
            }
            Ok(())
        }
        Expr::Object(props) => {
            for prop in props {
                match prop {
                    ObjectProp::KeyValue { key, value } => {
                        if let ObjectKey::Computed(k) = key {
                            validate_expr(k, mode, locals, next)?;
                        }
                        validate_expr(value, mode, locals, next)?;
                    }
                    ObjectProp::Spread(e) => validate_expr(e, mode, locals, next)?,
                }
            }
            Ok(())
        }
        Expr::Unary { expr, .. } => validate_expr(expr, mode, locals, next),
        Expr::Update { target, .. } => validate_target(target, mode, locals, next),
        Expr::Binary { left, right, .. } | Expr::Logical { left, right, .. } => {
            validate_expr(left, mode, locals, next)?;
            validate_expr(right, mode, locals, next)
        }
        Expr::Conditional {
            test,
            consequent,
            alternate,
        } => {
            validate_expr(test, mode, locals, next)?;
            validate_expr(consequent, mode, locals, next)?;
            validate_expr(alternate, mode, locals, next)
        }
        Expr::Assign { target, value, .. } => {
            validate_target(target, mode, locals, next)?;
            validate_expr(value, mode, locals, next)
        }
        Expr::Member { object, prop } => {
            if matches!(object.as_ref(), Expr::Ident(n) if n == "Math") && prop == "random" {
                return Err(ExprError::Forbidden("Math.random".to_string()));
            }
            validate_expr(object, mode, locals, next)
        }
        Expr::Index { object, index } => {
            if matches!(object.as_ref(), Expr::Ident(n) if n == "Math")
                && matches!(index.as_ref(), Expr::Literal(Literal::String(s)) if s == "random")
            {
                return Err(ExprError::Forbidden("Math.random".to_string()));
            }
            validate_expr(object, mode, locals, next)?;
            validate_expr(index, mode, locals, next)
        }
        Expr::Call { callee, args } => {
            validate_expr(callee, mode, locals, next)?;
            for arg in args {
                match arg {
                    CallArg::Expr(e) | CallArg::Spread(e) => validate_expr(e, mode, locals, next)?,
                }
            }
            Ok(())
        }
        Expr::OptionalChain { base, ops } => {
            if matches!(base.as_ref(), Expr::Ident(n) if n == "Math")
                && let Some(first) = ops.first()
            {
                match first {
                    ChainOp::Member { prop, .. } if prop == "random" => {
                        return Err(ExprError::Forbidden("Math.random".to_string()));
                    }
                    ChainOp::Index {
                        index: Expr::Literal(Literal::String(s)),
                        ..
                    } if s == "random" => {
                        return Err(ExprError::Forbidden("Math.random".to_string()));
                    }
                    _ => {}
                }
            }
            validate_expr(base, mode, locals, next)?;
            for op in ops {
                match op {
                    ChainOp::Member { .. } => {}
                    ChainOp::Index { index, .. } => validate_expr(index, mode, locals, next)?,
                    ChainOp::Call { args, .. } => {
                        for arg in args {
                            match arg {
                                CallArg::Expr(e) | CallArg::Spread(e) => {
                                    validate_expr(e, mode, locals, next)?;
                                }
                            }
                        }
                    }
                }
            }
            Ok(())
        }
        Expr::Function(f) => {
            let mut inner_locals = locals.clone();
            if let Some(name) = &f.name {
                if is_forbidden_ident(name) {
                    return Err(ExprError::Forbidden(name.clone()));
                }
                inner_locals.insert(name.clone());
            }
            for p in &f.params {
                validate_pattern(&p.pattern, mode, &inner_locals, next)?;
                collect_pattern_names(&p.pattern, &mut inner_locals, next)?;
                if let Some(d) = &p.default {
                    validate_expr(d, mode, &inner_locals, next)?;
                }
            }
            match &f.body {
                FunctionBody::Block(stmts) => {
                    collect_hoisted_decls(stmts, &mut inner_locals, next)?;
                    for s in stmts {
                        validate_stmt(s, mode, &inner_locals, false, false, next)?;
                    }
                }
                FunctionBody::Expr(e) => validate_expr(e, mode, &inner_locals, next)?,
            }
            Ok(())
        }
        Expr::Sequence(items) => {
            for item in items {
                validate_expr(item, mode, locals, next)?;
            }
            Ok(())
        }
    }
}
