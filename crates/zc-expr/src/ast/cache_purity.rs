use super::*;

pub(crate) const UNSAFE_META_PROPS: &[&str] = &["__proto__", "constructor", "prototype"];

pub(crate) const MUTATING_METHODS: &[&str] = &[
    "push",
    "pop",
    "shift",
    "unshift",
    "splice",
    "sort",
    "reverse",
    "fill",
    "copyWithin",
    "set",
    "delete",
    "clear",
];

/// Static preview-cache purity classifier matching Spec 03 §6.5.
///
/// Returns `true` when the expression is statically guaranteed not to mutate
/// non-fresh-local objects/arrays, invoke `delete` on non-fresh-local values,
/// or access `__proto__` / `constructor` / `prototype`.
///
/// Pure expressions (math, `wiggle`, `seedRandom`/`random`, property reads,
/// `toScreen`, and mutations restricted to fresh local arrays/objects) return
/// `true`.
pub fn is_cacheable(program: &Program) -> bool {
    let mut fresh_locals = BTreeSet::new();
    for stmt in &program.body {
        if !stmt_is_cacheable(stmt, &mut fresh_locals) {
            return false;
        }
    }
    true
}

pub(crate) fn is_unsafe_meta_prop(prop: &str) -> bool {
    UNSAFE_META_PROPS.contains(&prop)
}

pub(crate) fn is_mutating_method(method: &str) -> bool {
    MUTATING_METHODS.contains(&method)
}

pub(crate) fn expr_produces_fresh_value(expr: &Expr) -> bool {
    match expr {
        Expr::Array(_) | Expr::Object(_) => true,
        Expr::Call { callee, .. } => match callee.as_ref() {
            Expr::Ident(name) => matches!(
                name.as_str(),
                "add"
                    | "sub"
                    | "mul"
                    | "div"
                    | "clamp"
                    | "cross"
                    | "normalize"
                    | "lerp"
                    | "linear"
                    | "ease"
                    | "easeIn"
                    | "easeOut"
                    | "catmullRom"
                    | "lookAt"
                    | "wiggle"
                    | "toWorld"
                    | "fromWorld"
                    | "worldPosition"
                    | "worldRotation"
                    | "toScreen"
                    | "fromScreen"
                    | "Array"
            ),
            Expr::Member { object, prop } => {
                if matches!(object.as_ref(), Expr::Ident(n) if n == "Object") {
                    matches!(prop.as_str(), "keys" | "values" | "entries")
                } else if matches!(object.as_ref(), Expr::Ident(n) if n == "Array") {
                    prop == "from"
                } else if matches!(object.as_ref(), Expr::Ident(n) if n == "JSON") {
                    prop == "parse"
                } else {
                    matches!(prop.as_str(), "slice" | "map" | "filter" | "concat")
                }
            }
            _ => false,
        },
        _ => false,
    }
}

pub(crate) fn root_is_fresh_local(expr: &Expr, fresh_locals: &BTreeSet<String>) -> bool {
    match expr {
        Expr::Array(_) | Expr::Object(_) => true,
        Expr::Ident(name) => fresh_locals.contains(name),
        _ => false,
    }
}

pub(crate) fn pattern_is_cacheable(pattern: &Pattern, fresh_locals: &mut BTreeSet<String>) -> bool {
    match pattern {
        Pattern::Ident(name) => {
            fresh_locals.remove(name);
            true
        }
        Pattern::Array(elems) => {
            for elem in elems {
                match elem {
                    ArrayPatternElem::Hole => {}
                    ArrayPatternElem::Binding { pattern, default } => {
                        if let Some(d) = default
                            && !expr_is_cacheable(d, fresh_locals)
                        {
                            return false;
                        }
                        if !pattern_is_cacheable(pattern, fresh_locals) {
                            return false;
                        }
                    }
                    ArrayPatternElem::Rest(name) => {
                        fresh_locals.insert(name.clone());
                    }
                }
            }
            true
        }
        Pattern::Object(props) => {
            for prop in props {
                match prop {
                    ObjectPatternProp::Prop {
                        key,
                        pattern,
                        default,
                    } => {
                        if is_unsafe_meta_prop(key) {
                            return false;
                        }
                        if let Some(d) = default
                            && !expr_is_cacheable(d, fresh_locals)
                        {
                            return false;
                        }
                        if !pattern_is_cacheable(pattern, fresh_locals) {
                            return false;
                        }
                    }
                    ObjectPatternProp::Rest(name) => {
                        fresh_locals.insert(name.clone());
                    }
                }
            }
            true
        }
    }
}

pub(crate) fn stmt_is_cacheable(stmt: &Stmt, fresh_locals: &mut BTreeSet<String>) -> bool {
    match stmt {
        Stmt::Empty | Stmt::Break | Stmt::Continue => true,
        Stmt::Expr(e) | Stmt::Throw(e) => expr_is_cacheable(e, fresh_locals),
        Stmt::Return(opt) => opt
            .as_ref()
            .is_none_or(|e| expr_is_cacheable(e, fresh_locals)),
        Stmt::Block(stmts) => {
            let mut inner = fresh_locals.clone();
            for s in stmts {
                if !stmt_is_cacheable(s, &mut inner) {
                    return false;
                }
            }
            // Any variable invalidated inside the block must also be invalidated outside.
            fresh_locals.retain(|k| inner.contains(k));
            true
        }
        Stmt::VarDecl { decls, .. } => {
            for d in decls {
                if let Some(init) = &d.init
                    && !expr_is_cacheable(init, fresh_locals)
                {
                    return false;
                }
                match &d.pattern {
                    Pattern::Ident(name) => {
                        if d.init.as_ref().is_some_and(expr_produces_fresh_value) {
                            fresh_locals.insert(name.clone());
                        } else {
                            fresh_locals.remove(name);
                        }
                    }
                    other => {
                        if !pattern_is_cacheable(other, fresh_locals) {
                            return false;
                        }
                    }
                }
            }
            true
        }
        Stmt::FunctionDecl(f) => {
            let mut fn_fresh = BTreeSet::new();
            for p in &f.params {
                if let Some(d) = &p.default
                    && !expr_is_cacheable(d, &mut fn_fresh)
                {
                    return false;
                }
                if !pattern_is_cacheable(&p.pattern, &mut fn_fresh) {
                    return false;
                }
            }
            for s in &f.body {
                if !stmt_is_cacheable(s, &mut fn_fresh) {
                    return false;
                }
            }
            true
        }
        Stmt::If {
            test,
            consequent,
            alternate,
        } => {
            if !expr_is_cacheable(test, fresh_locals) {
                return false;
            }
            let mut then_fresh = fresh_locals.clone();
            if !stmt_is_cacheable(consequent, &mut then_fresh) {
                return false;
            }
            let mut else_fresh = fresh_locals.clone();
            if let Some(alt) = alternate
                && !stmt_is_cacheable(alt, &mut else_fresh)
            {
                return false;
            }
            fresh_locals.retain(|k| then_fresh.contains(k) && else_fresh.contains(k));
            true
        }
        Stmt::While { test, body } => {
            collect_loop_invalidated_vars(None, Some(test), body, None, fresh_locals);
            let mut iter_fresh = fresh_locals.clone();
            if !expr_is_cacheable(test, &mut iter_fresh)
                || !stmt_is_cacheable(body, &mut iter_fresh)
            {
                return false;
            }
            fresh_locals.retain(|k| iter_fresh.contains(k));
            true
        }
        Stmt::DoWhile { body, test } => {
            collect_loop_invalidated_vars(None, Some(test), body, None, fresh_locals);
            let mut iter_fresh = fresh_locals.clone();
            if !stmt_is_cacheable(body, &mut iter_fresh)
                || !expr_is_cacheable(test, &mut iter_fresh)
            {
                return false;
            }
            fresh_locals.retain(|k| iter_fresh.contains(k));
            true
        }
        Stmt::For(f) => {
            let mut loop_fresh = fresh_locals.clone();
            if let Some(init) = &f.init {
                match init {
                    ForInit::VarDecl { kind, decls } => {
                        let s = Stmt::VarDecl {
                            kind: *kind,
                            decls: decls.clone(),
                        };
                        if !stmt_is_cacheable(&s, &mut loop_fresh) {
                            return false;
                        }
                    }
                    ForInit::Expr(e) => {
                        if !expr_is_cacheable(e, &mut loop_fresh) {
                            return false;
                        }
                    }
                }
            }
            collect_loop_invalidated_vars(
                None,
                f.test.as_ref(),
                &f.body,
                f.update.as_ref(),
                &mut loop_fresh,
            );
            let mut iter_fresh = loop_fresh.clone();
            if let Some(t) = &f.test
                && !expr_is_cacheable(t, &mut iter_fresh)
            {
                return false;
            }
            if !stmt_is_cacheable(&f.body, &mut iter_fresh) {
                return false;
            }
            if let Some(u) = &f.update
                && !expr_is_cacheable(u, &mut iter_fresh)
            {
                return false;
            }
            loop_fresh.retain(|k| iter_fresh.contains(k));
            fresh_locals.retain(|k| loop_fresh.contains(k));
            true
        }
        Stmt::ForOf(f) => {
            if !expr_is_cacheable(&f.iterable, fresh_locals) {
                return false;
            }
            let mut loop_fresh = fresh_locals.clone();
            collect_loop_invalidated_vars(Some(&f.target), None, &f.body, None, &mut loop_fresh);
            let mut iter_fresh = loop_fresh.clone();
            if !pattern_is_cacheable(&f.target, &mut iter_fresh) {
                return false;
            }
            if !stmt_is_cacheable(&f.body, &mut iter_fresh) {
                return false;
            }
            loop_fresh.retain(|k| iter_fresh.contains(k));
            fresh_locals.retain(|k| loop_fresh.contains(k));
            true
        }
        Stmt::ForIn(f) => {
            if !expr_is_cacheable(&f.object, fresh_locals) {
                return false;
            }
            let mut loop_fresh = fresh_locals.clone();
            collect_loop_invalidated_vars(Some(&f.target), None, &f.body, None, &mut loop_fresh);
            let mut iter_fresh = loop_fresh.clone();
            if !pattern_is_cacheable(&f.target, &mut iter_fresh) {
                return false;
            }
            if !stmt_is_cacheable(&f.body, &mut iter_fresh) {
                return false;
            }
            loop_fresh.retain(|k| iter_fresh.contains(k));
            fresh_locals.retain(|k| loop_fresh.contains(k));
            true
        }
        Stmt::Switch {
            discriminant,
            cases,
        } => {
            if !expr_is_cacheable(discriminant, fresh_locals) {
                return false;
            }
            for c in cases {
                if let Some(t) = &c.test
                    && !expr_is_cacheable(t, fresh_locals)
                {
                    return false;
                }
                for s in &c.consequent {
                    if !stmt_is_cacheable(s, fresh_locals) {
                        return false;
                    }
                }
            }
            true
        }
        Stmt::Try(t) => {
            for s in &t.block {
                if !stmt_is_cacheable(s, fresh_locals) {
                    return false;
                }
            }
            if let Some(cb) = &t.catch_body {
                let mut catch_fresh = fresh_locals.clone();
                if let Some(p) = &t.catch_param
                    && !pattern_is_cacheable(p, &mut catch_fresh)
                {
                    return false;
                }
                for s in cb {
                    if !stmt_is_cacheable(s, &mut catch_fresh) {
                        return false;
                    }
                }
                fresh_locals.retain(|k| catch_fresh.contains(k));
            }
            if let Some(fb) = &t.finally_body {
                for s in fb {
                    if !stmt_is_cacheable(s, fresh_locals) {
                        return false;
                    }
                }
            }
            true
        }
    }
}

pub(crate) fn expr_is_cacheable(expr: &Expr, fresh_locals: &mut BTreeSet<String>) -> bool {
    match expr {
        Expr::Literal(_) => true,
        Expr::Ident(name) => !is_unsafe_meta_prop(name),
        Expr::Template(parts) => parts.iter().all(|p| match p {
            TemplatePart::Text(_) => true,
            TemplatePart::Expr(e) => expr_is_cacheable(e, fresh_locals),
        }),
        Expr::Array(elems) => elems.iter().all(|elem| match elem {
            ArrayElem::Expr(e) | ArrayElem::Spread(e) => expr_is_cacheable(e, fresh_locals),
        }),
        Expr::Object(props) => props.iter().all(|prop| match prop {
            ObjectProp::KeyValue { key, value } => {
                let key_ok = match key {
                    ObjectKey::Static(k) => !is_unsafe_meta_prop(k),
                    ObjectKey::Computed(e) => expr_is_cacheable(e, fresh_locals),
                };
                key_ok && expr_is_cacheable(value, fresh_locals)
            }
            ObjectProp::Spread(e) => expr_is_cacheable(e, fresh_locals),
        }),
        Expr::Unary { op, expr } => {
            if *op == UnaryOp::Delete {
                match expr.as_ref() {
                    Expr::Member { object, prop } => {
                        if is_unsafe_meta_prop(prop) || !root_is_fresh_local(object, fresh_locals) {
                            return false;
                        }
                        expr_is_cacheable(object, fresh_locals)
                    }
                    Expr::Index { object, index } => {
                        if matches!(index.as_ref(), Expr::Literal(Literal::String(s)) if is_unsafe_meta_prop(s))
                        {
                            return false;
                        }
                        if !root_is_fresh_local(object, fresh_locals) {
                            return false;
                        }
                        expr_is_cacheable(object, fresh_locals)
                            && expr_is_cacheable(index, fresh_locals)
                    }
                    _ => false,
                }
            } else {
                expr_is_cacheable(expr, fresh_locals)
            }
        }
        Expr::Update { target, .. } => match target.as_ref() {
            AssignTarget::Ident(name) => {
                fresh_locals.remove(name);
                true
            }
            AssignTarget::Member { object, prop } => {
                if is_unsafe_meta_prop(prop) || !root_is_fresh_local(object, fresh_locals) {
                    return false;
                }
                expr_is_cacheable(object, fresh_locals)
            }
            AssignTarget::Index { object, index } => {
                if matches!(index, Expr::Literal(Literal::String(s)) if is_unsafe_meta_prop(s)) {
                    return false;
                }
                if !root_is_fresh_local(object, fresh_locals) {
                    return false;
                }
                expr_is_cacheable(object, fresh_locals) && expr_is_cacheable(index, fresh_locals)
            }
        },
        Expr::Binary { left, right, .. } | Expr::Logical { left, right, .. } => {
            expr_is_cacheable(left, fresh_locals) && expr_is_cacheable(right, fresh_locals)
        }
        Expr::Conditional {
            test,
            consequent,
            alternate,
        } => {
            expr_is_cacheable(test, fresh_locals)
                && expr_is_cacheable(consequent, fresh_locals)
                && expr_is_cacheable(alternate, fresh_locals)
        }
        Expr::Assign { target, value, .. } => {
            if !expr_is_cacheable(value, fresh_locals) {
                return false;
            }
            match target.as_ref() {
                AssignTarget::Ident(name) => {
                    if expr_produces_fresh_value(value) {
                        fresh_locals.insert(name.clone());
                    } else {
                        fresh_locals.remove(name);
                    }
                    true
                }
                AssignTarget::Member { object, prop } => {
                    if is_unsafe_meta_prop(prop) || !root_is_fresh_local(object, fresh_locals) {
                        return false;
                    }
                    expr_is_cacheable(object, fresh_locals)
                }
                AssignTarget::Index { object, index } => {
                    if matches!(index, Expr::Literal(Literal::String(s)) if is_unsafe_meta_prop(s))
                    {
                        return false;
                    }
                    if !root_is_fresh_local(object, fresh_locals) {
                        return false;
                    }
                    expr_is_cacheable(object, fresh_locals)
                        && expr_is_cacheable(index, fresh_locals)
                }
            }
        }
        Expr::Member { object, prop } => {
            if is_unsafe_meta_prop(prop) {
                return false;
            }
            expr_is_cacheable(object, fresh_locals)
        }
        Expr::Index { object, index } => {
            if matches!(index.as_ref(), Expr::Literal(Literal::String(s)) if is_unsafe_meta_prop(s))
            {
                return false;
            }
            expr_is_cacheable(object, fresh_locals) && expr_is_cacheable(index, fresh_locals)
        }
        Expr::Call { callee, args } => {
            // Check mutating methods on non-fresh receivers and Object.assign / defineProperty.
            if let Expr::Member { object, prop } = callee.as_ref() {
                if is_unsafe_meta_prop(prop) {
                    return false;
                }
                if matches!(object.as_ref(), Expr::Ident(n) if n == "Object") {
                    if matches!(
                        prop.as_str(),
                        "defineProperty" | "defineProperties" | "setPrototypeOf"
                    ) {
                        return false;
                    }
                    if prop == "assign" {
                        let first_is_fresh = args.first().is_some_and(|a| match a {
                            CallArg::Expr(e) => root_is_fresh_local(e, fresh_locals),
                            CallArg::Spread(_) => false,
                        });
                        if !first_is_fresh {
                            return false;
                        }
                    }
                } else if is_mutating_method(prop) && !root_is_fresh_local(object, fresh_locals) {
                    return false;
                }
            }
            if !expr_is_cacheable(callee, fresh_locals) {
                return false;
            }
            args.iter().all(|a| match a {
                CallArg::Expr(e) | CallArg::Spread(e) => expr_is_cacheable(e, fresh_locals),
            })
        }
        Expr::OptionalChain { base, ops } => {
            if !expr_is_cacheable(base, fresh_locals) {
                return false;
            }
            let base_is_fresh = root_is_fresh_local(base, fresh_locals);
            for (idx, op) in ops.iter().enumerate() {
                match op {
                    ChainOp::Member { prop, .. } => {
                        if is_unsafe_meta_prop(prop) {
                            return false;
                        }
                        if is_mutating_method(prop)
                            && matches!(ops.get(idx + 1), Some(ChainOp::Call { .. }))
                            && !(idx == 0 && base_is_fresh)
                        {
                            return false;
                        }
                    }
                    ChainOp::Index { index, .. } => {
                        if matches!(index, Expr::Literal(Literal::String(s)) if is_unsafe_meta_prop(s))
                        {
                            return false;
                        }
                        if !expr_is_cacheable(index, fresh_locals) {
                            return false;
                        }
                    }
                    ChainOp::Call { args, .. } => {
                        for a in args {
                            let e = match a {
                                CallArg::Expr(e) | CallArg::Spread(e) => e,
                            };
                            if !expr_is_cacheable(e, fresh_locals) {
                                return false;
                            }
                        }
                    }
                }
            }
            true
        }
        Expr::Function(f) => {
            let mut fn_fresh = BTreeSet::new();
            for p in &f.params {
                if let Some(d) = &p.default
                    && !expr_is_cacheable(d, &mut fn_fresh)
                {
                    return false;
                }
                if !pattern_is_cacheable(&p.pattern, &mut fn_fresh) {
                    return false;
                }
            }
            match &f.body {
                FunctionBody::Block(stmts) => {
                    stmts.iter().all(|s| stmt_is_cacheable(s, &mut fn_fresh))
                }
                FunctionBody::Expr(e) => expr_is_cacheable(e, &mut fn_fresh),
            }
        }
        Expr::Sequence(items) => items.iter().all(|e| expr_is_cacheable(e, fresh_locals)),
    }
}

/// Removes from `fresh_locals` every identifier that may be assigned, updated
/// (`++`/`--`), or pattern-bound anywhere within a loop's target, test, body,
/// or update expression before checking the loop once.
pub(crate) fn collect_loop_invalidated_vars(
    target: Option<&Pattern>,
    test: Option<&Expr>,
    body: &Stmt,
    update: Option<&Expr>,
    fresh_locals: &mut BTreeSet<String>,
) {
    if fresh_locals.is_empty() {
        return;
    }
    if let Some(p) = target {
        collect_pattern_invalidated_vars(p, fresh_locals);
    }
    if let Some(t) = test {
        collect_expr_invalidated_vars(t, fresh_locals);
    }
    collect_stmt_invalidated_vars(body, fresh_locals);
    if let Some(u) = update {
        collect_expr_invalidated_vars(u, fresh_locals);
    }
}

pub(crate) fn collect_pattern_invalidated_vars(
    pattern: &Pattern,
    fresh_locals: &mut BTreeSet<String>,
) {
    if fresh_locals.is_empty() {
        return;
    }
    match pattern {
        Pattern::Ident(name) => {
            fresh_locals.remove(name);
        }
        Pattern::Array(elems) => {
            for elem in elems {
                match elem {
                    ArrayPatternElem::Hole => {}
                    ArrayPatternElem::Binding { pattern, default } => {
                        if let Some(d) = default {
                            collect_expr_invalidated_vars(d, fresh_locals);
                        }
                        collect_pattern_invalidated_vars(pattern, fresh_locals);
                    }
                    ArrayPatternElem::Rest(name) => {
                        fresh_locals.remove(name);
                    }
                }
            }
        }
        Pattern::Object(props) => {
            for prop in props {
                match prop {
                    ObjectPatternProp::Prop {
                        pattern, default, ..
                    } => {
                        if let Some(d) = default {
                            collect_expr_invalidated_vars(d, fresh_locals);
                        }
                        collect_pattern_invalidated_vars(pattern, fresh_locals);
                    }
                    ObjectPatternProp::Rest(name) => {
                        fresh_locals.remove(name);
                    }
                }
            }
        }
    }
}

pub(crate) fn collect_stmt_invalidated_vars(stmt: &Stmt, fresh_locals: &mut BTreeSet<String>) {
    if fresh_locals.is_empty() {
        return;
    }
    match stmt {
        Stmt::Empty | Stmt::Break | Stmt::Continue => {}
        Stmt::Expr(e) | Stmt::Throw(e) => collect_expr_invalidated_vars(e, fresh_locals),
        Stmt::Return(opt) => {
            if let Some(e) = opt {
                collect_expr_invalidated_vars(e, fresh_locals);
            }
        }
        Stmt::Block(stmts) => {
            for s in stmts {
                collect_stmt_invalidated_vars(s, fresh_locals);
            }
        }
        Stmt::VarDecl { decls, .. } => {
            for d in decls {
                if let Some(init) = &d.init {
                    collect_expr_invalidated_vars(init, fresh_locals);
                }
                collect_pattern_invalidated_vars(&d.pattern, fresh_locals);
            }
        }
        Stmt::FunctionDecl(f) => {
            fresh_locals.remove(&f.name);
            for p in &f.params {
                if let Some(d) = &p.default {
                    collect_expr_invalidated_vars(d, fresh_locals);
                }
                collect_pattern_invalidated_vars(&p.pattern, fresh_locals);
            }
            for s in &f.body {
                collect_stmt_invalidated_vars(s, fresh_locals);
            }
        }
        Stmt::If {
            test,
            consequent,
            alternate,
        } => {
            collect_expr_invalidated_vars(test, fresh_locals);
            collect_stmt_invalidated_vars(consequent, fresh_locals);
            if let Some(alt) = alternate {
                collect_stmt_invalidated_vars(alt, fresh_locals);
            }
        }
        Stmt::While { test, body } => {
            collect_expr_invalidated_vars(test, fresh_locals);
            collect_stmt_invalidated_vars(body, fresh_locals);
        }
        Stmt::DoWhile { body, test } => {
            collect_stmt_invalidated_vars(body, fresh_locals);
            collect_expr_invalidated_vars(test, fresh_locals);
        }
        Stmt::For(f) => {
            if let Some(init) = &f.init {
                match init {
                    ForInit::VarDecl { decls, .. } => {
                        for d in decls {
                            if let Some(i) = &d.init {
                                collect_expr_invalidated_vars(i, fresh_locals);
                            }
                            collect_pattern_invalidated_vars(&d.pattern, fresh_locals);
                        }
                    }
                    ForInit::Expr(e) => collect_expr_invalidated_vars(e, fresh_locals),
                }
            }
            if let Some(t) = &f.test {
                collect_expr_invalidated_vars(t, fresh_locals);
            }
            collect_stmt_invalidated_vars(&f.body, fresh_locals);
            if let Some(u) = &f.update {
                collect_expr_invalidated_vars(u, fresh_locals);
            }
        }
        Stmt::ForOf(f) => {
            collect_expr_invalidated_vars(&f.iterable, fresh_locals);
            collect_pattern_invalidated_vars(&f.target, fresh_locals);
            collect_stmt_invalidated_vars(&f.body, fresh_locals);
        }
        Stmt::ForIn(f) => {
            collect_expr_invalidated_vars(&f.object, fresh_locals);
            collect_pattern_invalidated_vars(&f.target, fresh_locals);
            collect_stmt_invalidated_vars(&f.body, fresh_locals);
        }
        Stmt::Switch {
            discriminant,
            cases,
        } => {
            collect_expr_invalidated_vars(discriminant, fresh_locals);
            for c in cases {
                if let Some(t) = &c.test {
                    collect_expr_invalidated_vars(t, fresh_locals);
                }
                for s in &c.consequent {
                    collect_stmt_invalidated_vars(s, fresh_locals);
                }
            }
        }
        Stmt::Try(t) => {
            for s in &t.block {
                collect_stmt_invalidated_vars(s, fresh_locals);
            }
            if let Some(p) = &t.catch_param {
                collect_pattern_invalidated_vars(p, fresh_locals);
            }
            if let Some(cb) = &t.catch_body {
                for s in cb {
                    collect_stmt_invalidated_vars(s, fresh_locals);
                }
            }
            if let Some(fb) = &t.finally_body {
                for s in fb {
                    collect_stmt_invalidated_vars(s, fresh_locals);
                }
            }
        }
    }
}

pub(crate) fn collect_expr_invalidated_vars(expr: &Expr, fresh_locals: &mut BTreeSet<String>) {
    if fresh_locals.is_empty() {
        return;
    }
    match expr {
        Expr::Literal(_) | Expr::Ident(_) => {}
        Expr::Template(parts) => {
            for p in parts {
                if let TemplatePart::Expr(e) = p {
                    collect_expr_invalidated_vars(e, fresh_locals);
                }
            }
        }
        Expr::Array(elems) => {
            for elem in elems {
                match elem {
                    ArrayElem::Expr(e) | ArrayElem::Spread(e) => {
                        collect_expr_invalidated_vars(e, fresh_locals);
                    }
                }
            }
        }
        Expr::Object(props) => {
            for prop in props {
                match prop {
                    ObjectProp::KeyValue { key, value } => {
                        if let ObjectKey::Computed(e) = key {
                            collect_expr_invalidated_vars(e, fresh_locals);
                        }
                        collect_expr_invalidated_vars(value, fresh_locals);
                    }
                    ObjectProp::Spread(e) => collect_expr_invalidated_vars(e, fresh_locals),
                }
            }
        }
        Expr::Unary { expr, .. } => collect_expr_invalidated_vars(expr, fresh_locals),
        Expr::Update { target, .. } => match target.as_ref() {
            AssignTarget::Ident(name) => {
                fresh_locals.remove(name);
            }
            AssignTarget::Member { object, .. } => {
                collect_expr_invalidated_vars(object, fresh_locals);
            }
            AssignTarget::Index { object, index } => {
                collect_expr_invalidated_vars(object, fresh_locals);
                collect_expr_invalidated_vars(index, fresh_locals);
            }
        },
        Expr::Binary { left, right, .. } | Expr::Logical { left, right, .. } => {
            collect_expr_invalidated_vars(left, fresh_locals);
            collect_expr_invalidated_vars(right, fresh_locals);
        }
        Expr::Conditional {
            test,
            consequent,
            alternate,
        } => {
            collect_expr_invalidated_vars(test, fresh_locals);
            collect_expr_invalidated_vars(consequent, fresh_locals);
            collect_expr_invalidated_vars(alternate, fresh_locals);
        }
        Expr::Assign { target, value, .. } => {
            collect_expr_invalidated_vars(value, fresh_locals);
            match target.as_ref() {
                AssignTarget::Ident(name) => {
                    fresh_locals.remove(name);
                }
                AssignTarget::Member { object, .. } => {
                    collect_expr_invalidated_vars(object, fresh_locals);
                }
                AssignTarget::Index { object, index } => {
                    collect_expr_invalidated_vars(object, fresh_locals);
                    collect_expr_invalidated_vars(index, fresh_locals);
                }
            }
        }
        Expr::Member { object, .. } => collect_expr_invalidated_vars(object, fresh_locals),
        Expr::Index { object, index } => {
            collect_expr_invalidated_vars(object, fresh_locals);
            collect_expr_invalidated_vars(index, fresh_locals);
        }
        Expr::Call { callee, args } => {
            collect_expr_invalidated_vars(callee, fresh_locals);
            for a in args {
                match a {
                    CallArg::Expr(e) | CallArg::Spread(e) => {
                        collect_expr_invalidated_vars(e, fresh_locals);
                    }
                }
            }
        }
        Expr::OptionalChain { base, ops } => {
            collect_expr_invalidated_vars(base, fresh_locals);
            for op in ops {
                match op {
                    ChainOp::Member { .. } => {}
                    ChainOp::Index { index, .. } => {
                        collect_expr_invalidated_vars(index, fresh_locals);
                    }
                    ChainOp::Call { args, .. } => {
                        for a in args {
                            match a {
                                CallArg::Expr(e) | CallArg::Spread(e) => {
                                    collect_expr_invalidated_vars(e, fresh_locals);
                                }
                            }
                        }
                    }
                }
            }
        }
        Expr::Function(f) => {
            for p in &f.params {
                if let Some(d) = &p.default {
                    collect_expr_invalidated_vars(d, fresh_locals);
                }
                collect_pattern_invalidated_vars(&p.pattern, fresh_locals);
            }
            match &f.body {
                FunctionBody::Block(stmts) => {
                    for s in stmts {
                        collect_stmt_invalidated_vars(s, fresh_locals);
                    }
                }
                FunctionBody::Expr(e) => collect_expr_invalidated_vars(e, fresh_locals),
            }
        }
        Expr::Sequence(items) => {
            for e in items {
                collect_expr_invalidated_vars(e, fresh_locals);
            }
        }
    }
}
