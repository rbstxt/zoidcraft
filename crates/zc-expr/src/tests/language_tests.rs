use super::*;

#[test]
pub(crate) fn arithmetic_precedence_bitwise_and_logical() {
    assert_eq!(eval_plus("2 + 3 * 4"), Value::Number(14.0));
    assert_eq!(eval_plus("(2 + 3) * 4"), Value::Number(20.0));
    assert_eq!(eval_plus("2 ** 3 ** 2"), Value::Number(512.0));
    assert_eq!(eval_plus("17 % 5"), Value::Number(2.0));
    assert_eq!(eval_plus("(5 & 3) | (1 << 3)"), Value::Number(9.0));
    assert_eq!(eval_plus("7 ^ 3"), Value::Number(4.0));
    assert_eq!(eval_plus("~0"), Value::Number(-1.0));
    assert_eq!(eval_plus("-1 >>> 0"), Value::Number(4_294_967_295.0));
    assert_eq!(eval_plus("-8 >> 1"), Value::Number(-4.0));
    assert_eq!(eval_plus("1 === 1 && 2 !== 3"), Value::Bool(true));
    assert_eq!(eval_plus("1 == '1' && 1 !== '1'"), Value::Bool(true));
    assert_eq!(
        eval_plus("null ?? 'fallback'"),
        Value::String("fallback".into())
    );
    assert_eq!(eval_plus("0 ?? 99"), Value::Number(0.0));
    assert_eq!(eval_plus("false || 'ok'"), Value::String("ok".into()));
    assert_eq!(eval_plus("3 > 2 ? 10 : 20"), Value::Number(10.0));
    assert_eq!(eval_plus("typeof 42"), Value::String("number".into()));
    assert_eq!(eval_plus("typeof 'hi'"), Value::String("string".into()));
    // Like Zoidium, unknown names fail to compile, even inside `typeof` or a dead branch.
    for source in ["typeof undeclaredName", "true ? 1 : undeclaredName"] {
        assert_eq!(
            eval(
                source,
                &BasicContext::default(),
                &EvalConfig::expressions_plus()
            ),
            Err(ExprError::ReferenceError("undeclaredName".into()))
        );
    }
}

#[test]
pub(crate) fn vector_arithmetic_and_builtins() {
    assert_eq!(
        eval_plus("[1, 2, 3] + [4, 5, 6]"),
        Value::vec3(5.0, 7.0, 9.0)
    );
    assert_eq!(eval_plus("[10, 20] - [3, 5]"), Value::vec2(7.0, 15.0));
    assert_eq!(eval_plus("[2, 3, 4] * 2"), Value::vec3(4.0, 6.0, 8.0));
    assert_eq!(eval_plus("10 + [1, 2]"), Value::vec2(11.0, 12.0));
    assert_eq!(eval_plus("[8, 12] / 4"), Value::vec2(2.0, 3.0));
    assert_eq!(eval_plus("[2, 3] * [4, 5]"), Value::vec2(8.0, 15.0));
    assert_eq!(eval_plus("-[1, -2, 3]"), Value::vec3(-1.0, 2.0, -3.0));
    assert_eq!(eval_plus("[10, 20, 30].length"), Value::Number(3.0));
    assert_eq!(eval_plus("[10, 20, 30][1]"), Value::Number(20.0));

    assert_eq!(
        eval_vanilla("add([1, 2], [3, 4, 5])"),
        Value::vec3(4.0, 6.0, 5.0)
    );
    assert_eq!(eval_vanilla("sub([5, 6], [1, 2])"), Value::vec2(4.0, 4.0));
    assert_eq!(
        eval_vanilla("mul([1, 2, 3], 3)"),
        Value::vec3(3.0, 6.0, 9.0)
    );
    assert_eq!(eval_vanilla("div([6, 9], 3)"), Value::vec2(2.0, 3.0));
    assert_eq!(
        eval_vanilla("dot([1, 2, 3], [4, 5, 6])"),
        Value::Number(32.0)
    );
    assert_eq!(
        eval_vanilla("cross([1, 0, 0], [0, 1, 0])"),
        Value::vec3(0.0, 0.0, 1.0)
    );
    assert_eq!(eval_vanilla("length([3, 4])"), Value::Number(5.0));
    assert_eq!(eval_vanilla("length([1, 2], [4, 6])"), Value::Number(5.0));
    let norm = eval_vanilla("normalize([0, 3, 4])").as_f64_vec().unwrap();
    assert!((norm[0] - 0.0).abs() < 1e-12);
    assert!((norm[1] - 0.6).abs() < 1e-12);
    assert!((norm[2] - 0.8).abs() < 1e-12);
    assert_eq!(
        eval_vanilla("clamp([-2, 0.5, 5], 0, 1)"),
        Value::vec3(0.0, 0.5, 1.0)
    );
    assert_eq!(
        eval_plus("const x = 15; clamp(x, 0, 10)"),
        Value::Number(10.0)
    );
    // P1-6: clamp does NOT swap inverted bounds (`Math.min(Math.max(5, 10), 0) === 0`).
    assert_eq!(
        eval_plus("const x = 5; clamp(x, 10, 0)"),
        Value::Number(0.0)
    );
    // Pure-CM3 scalar clamp retains CM3 array-only behavior (`[undefined]`).
    assert_eq!(
        eval_vanilla("clamp(15, 0, 10)"),
        Value::Array(vec![Value::Undefined])
    );
}

#[test]
pub(crate) fn control_flow_loops_switch_templates_and_optional_chaining() {
    let sum_for = eval_plus(
        "let s = 0; for (let i = 1; i <= 10; i++) { if (i === 5) continue; if (i === 9) break; s += i; } s",
    );
    // 1 + 2 + 3 + 4 + 6 + 7 + 8 = 31
    assert_eq!(sum_for, Value::Number(31.0));

    let sum_for_of = eval_plus("let acc = 0; for (const x of [2, 4, 6, 8]) { acc += x; } acc");
    assert_eq!(sum_for_of, Value::Number(20.0));

    let while_res = eval_plus("var n = 1; while (n < 16) { n *= 2; } n");
    assert_eq!(while_res, Value::Number(16.0));

    let switch_res = eval_plus(
        "let out = ''; switch (2) { case 1: out = 'a'; break; case 2: out += 'b'; case 3: out += 'c'; break; default: out = 'z'; } out",
    );
    assert_eq!(switch_res, Value::String("bc".into()));

    let tmpl = eval_plus("const name = 'Zoid'; `hello ${name} #${2 + 1}`");
    assert_eq!(tmpl, Value::String("hello Zoid #3".into()));

    assert_eq!(
        eval_plus("const o = { a: null }; o.a?.b.c()"),
        Value::Undefined
    );
    assert_eq!(
        eval_plus("const o = { a: { b: [10, 20] } }; o.a?.b?.[1]"),
        Value::Number(20.0)
    );

    let try_res =
        eval_plus("let r = 0; try { throw 'boom'; } catch (e) { r = e === 'boom' ? 7 : 0; } r");
    assert_eq!(try_res, Value::Number(7.0));
}

#[test]
pub(crate) fn arrow_functions_closures_hoisting_and_array_methods() {
    assert_eq!(
        eval_plus("const double = x => x * 2; double(21)"),
        Value::Number(42.0)
    );
    assert_eq!(
        eval_plus(
            "const sum = (a, b = 10, ...rest) => a + b + rest.reduce((x, y) => x + y, 0); sum(1, undefined, 2, 3)"
        ),
        Value::Number(16.0)
    );
    // Function hoisting & recursion
    assert_eq!(
        eval_plus("fact(5); function fact(n) { return n <= 1 ? 1 : n * fact(n - 1); }"),
        Value::Number(120.0)
    );
    // Lexical `for (let i = ...)` per-iteration closure capture
    assert_eq!(
        eval_plus(
            "const fns = []; for (let i = 0; i < 4; i++) { fns.push(() => i); } fns[0]() + fns[1]() + fns[2]() + fns[3]()"
        ),
        Value::Number(6.0)
    );
    // Higher-order array methods
    assert_eq!(
        eval_plus("[1, 2, 3, 4, 5].filter(x => x % 2 === 1).map(x => x * 10)"),
        Value::vec3(10.0, 30.0, 50.0)
    );
    // Destructuring & spread
    assert_eq!(
        eval_plus("const [a, , c = 9] = [1, 2]; const { x, y: z } = { x: 4, y: 5 }; a + c + x + z"),
        Value::Number(19.0)
    );
}

#[test]
pub(crate) fn resource_limits_and_error_fallback() {
    let ctx = BasicContext {
        value: Value::vec3(1.0, 2.0, 3.0),
        ..Default::default()
    };
    let tight = EvalConfig {
        mode: ExprMode::ExpressionsPlus,
        max_steps: 500,
        max_recursion: 16,
    };

    // Infinite loop hits step limit
    let step_err = eval("while (true) {}", &ctx, &tight).unwrap_err();
    assert_eq!(step_err, ExprError::StepLimitExceeded { limit: 500 });

    // Unbounded recursion hits recursion limit
    let rec_err = eval("function f(n) { return f(n + 1); } f(0)", &ctx, &tight).unwrap_err();
    assert_eq!(rec_err, ExprError::RecursionLimitExceeded { limit: 16 });

    // Step limit cannot be swallowed by try/catch
    let try_step_err = eval("try { while (true) {} } catch (e) { 123 }", &ctx, &tight).unwrap_err();
    assert_eq!(try_step_err, ExprError::StepLimitExceeded { limit: 500 });

    // Fallback returns property's own keyed/static value + diagnostic error
    let outcome = eval_with_fallback("while (true) {}", &ctx, &tight);
    assert_eq!(outcome.value, Value::vec3(1.0, 2.0, 3.0));
    assert_eq!(
        outcome.error,
        Some(ExprError::StepLimitExceeded { limit: 500 })
    );

    let syntax_fallback = eval_with_fallback("1 + * 2", &ctx, &tight);
    assert_eq!(syntax_fallback.value, Value::vec3(1.0, 2.0, 3.0));
    assert!(matches!(
        syntax_fallback.error,
        Some(ExprError::SyntaxError { .. })
    ));
}
