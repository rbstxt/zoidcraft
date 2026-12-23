use super::*;

#[test]
pub(crate) fn deterministic_random_seed_random_and_wiggle() {
    // Exact CM3 random(seed) = fract(10000 * sin(seed))
    let r = eval_vanilla("random(42)").as_f64().unwrap();
    let expected = {
        let v = 10_000.0 * 42.0_f64.sin();
        v - v.floor()
    };
    assert_near(r, expected, 1e-12);
    assert!((0.0..1.0).contains(&r));

    // Deterministic gaussRandom & shake
    let g1 = eval_vanilla("gaussRandom(7, 0.5, 0.25)").as_f64().unwrap();
    let g2 = eval_vanilla("gaussRandom(7, 0.5, 0.25)").as_f64().unwrap();
    assert_near(g1, g2, 0.0);

    let s1 = eval_vanilla("shake(12.5, 0.8, 3, 1, 0.5, 1)")
        .as_f64()
        .unwrap();
    let s2 = eval_vanilla("shake(12.5, 0.8, 3, 1, 0.5, 1)")
        .as_f64()
        .unwrap();
    assert_near(s1, s2, 0.0);

    // seedRandom(seed, timeless = true): invariant across frames and exact Zoidium formula
    let cfg = EvalConfig::expressions_plus();
    let ctx_f1 = BasicContext {
        frame: 1.0,
        ..Default::default()
    };
    let ctx_f2 = BasicContext {
        frame: 25.0,
        ..Default::default()
    };
    let timeless_src = "seedRandom(123, true); [random(), random(), random(10)]";
    let t_f1 = eval(timeless_src, &ctx_f1, &cfg).unwrap();
    let t_f2 = eval(timeless_src, &ctx_f2, &cfg).unwrap();
    assert_eq!(t_f1, t_f2);
    let t_vec = t_f1.as_f64_vec().unwrap();
    assert_near(t_vec[0], builtins::cm3_random(123.0), 1e-12);
    assert_near(t_vec[1], builtins::cm3_random(123.0 + 71.137), 1e-12);
    // 1-arg random(10) ALWAYS keeps CM3's 1-arg hash even after seedRandom()!
    assert_near(t_vec[2], builtins::cm3_random(10.0), 1e-12);

    // seedRandom(seed, timeless = false): varies across frames via `seed + frame * 17.173`
    let timed_src = "seedRandom(123, false); random()";
    let v_f1_a = eval(timed_src, &ctx_f1, &cfg).unwrap();
    let v_f1_b = eval(timed_src, &ctx_f1, &cfg).unwrap();
    let v_f2 = eval(timed_src, &ctx_f2, &cfg).unwrap();
    assert_eq!(v_f1_a, v_f1_b);
    assert_ne!(v_f1_a, v_f2);
    assert_near(
        v_f2.as_f64().unwrap(),
        builtins::cm3_random(123.0 + 25.0 * 17.173),
        1e-12,
    );

    // Unseeded 0-arg `random()` returns NaN in raw eval and triggers fallback error
    // with Zoidium's diagnostic message in `eval_with_fallback`.
    assert!(
        eval("random()", &ctx_f1, &cfg)
            .unwrap()
            .as_f64()
            .unwrap()
            .is_nan()
    );
    let ctx_num = BasicContext {
        value: Value::Number(7.0),
        ..Default::default()
    };
    let fb = eval_with_fallback("random() * 10", &ctx_num, &cfg);
    assert_eq!(fb.value, Value::Number(7.0));
    assert!(
        fb.error
            .as_ref()
            .is_some_and(|e| e.to_string().contains("needs a seed"))
    );

    // wiggle: exact Zoidium normalized sinusoid algorithm, defaults (1, 1, 2, 0.45, frame),
    // scalar amp returns scalar even on array base, array amp returns array of amp.len().
    let ctx_vec = BasicContext {
        frame: 15.0,
        value: Value::vec3(10.0, 20.0, 30.0),
        ..Default::default()
    };
    assert_eq!(
        eval("wiggle(2, [0, 0, 0])", &ctx_vec, &cfg).unwrap(),
        Value::vec3(10.0, 20.0, 30.0)
    );
    assert_eq!(
        eval("wiggle(2, 0)", &ctx_vec, &cfg).unwrap(),
        Value::Number(10.0)
    );
    let w1 = eval("wiggle(0.5, [5, 5, 5], 3, 0.5, frame)", &ctx_vec, &cfg).unwrap();
    let w2 = eval("wiggle(0.5, [5, 5, 5], 3, 0.5, frame)", &ctx_vec, &cfg).unwrap();
    assert_eq!(w1, w2);
    let w_vec = w1.as_f64_vec().unwrap();
    assert_eq!(w_vec.len(), 3);
    // Normalized sinusoid sum is bounded by `amp[i]` (`<= 5.0`).
    assert!((w_vec[0] - 10.0).abs() <= 5.0 + 1e-9);
    assert!((w_vec[1] - 20.0).abs() <= 5.0 + 1e-9);
    assert!((w_vec[2] - 30.0).abs() <= 5.0 + 1e-9);
}

#[test]
pub(crate) fn linear_ease_catmull_rom_angles_and_look_at() {
    // 3-arg CM3 linear (unclamped)
    assert_near(
        eval_vanilla("linear(10, 20, 0.25)").as_f64().unwrap(),
        12.5,
        1e-12,
    );
    assert_near(
        eval_vanilla("linear(10, 20, 2.0)").as_f64().unwrap(),
        30.0,
        1e-12,
    );
    assert_eq!(
        eval_vanilla("lerp([0, 10], [10, 20], 0.5)"),
        Value::vec2(5.0, 15.0)
    );

    // Pure-CM3 5-arg `linear(.5, 0, 1, 10, 20)` keeps CM3 3-arg semantics (`0`),
    // while extended programs (`const t = .5; ...`) opt into 5-arg AE remap (`15`).
    assert_near(
        eval_plus("linear(0.5, 0, 1, 10, 20)").as_f64().unwrap(),
        0.0,
        1e-12,
    );
    assert_near(
        eval_vanilla("linear(0.5, 0, 1, 10, 20)").as_f64().unwrap(),
        0.0,
        1e-12,
    );
    assert_near(
        eval_plus("const t = 0.5; linear(t, 0, 1, 100, 200)")
            .as_f64()
            .unwrap(),
        150.0,
        1e-12,
    );
    assert_near(
        eval_plus("const t = -5; linear(t, 0, 1, 100, 200)")
            .as_f64()
            .unwrap(),
        100.0,
        1e-12,
    );
    assert_near(
        eval_plus("const t = 5; linear(t, 0, 1, 100, 200)")
            .as_f64()
            .unwrap(),
        200.0,
        1e-12,
    );
    assert_eq!(
        eval_plus("const t = 0.5; linear(t, 0, 1, [0, 0], [10, 20])"),
        Value::vec2(5.0, 10.0)
    );

    // CM3 ease (including Cubic.OutIn) vs 5-arg AE ease / Quadratic easeIn / easeOut (1, 3, 5 args)
    assert_near(
        eval_vanilla("ease(0.5, 'Quadratic', 'In')")
            .as_f64()
            .unwrap(),
        0.25,
        1e-12,
    );
    assert_near(
        eval_vanilla("ease(0.5, 'Quadratic', 'InOut')")
            .as_f64()
            .unwrap(),
        0.5,
        1e-12,
    );
    assert_near(
        eval_vanilla("ease(0.25, 'Cubic', 'OutIn')")
            .as_f64()
            .unwrap(),
        0.4375,
        1e-12,
    );
    assert_near(
        eval_plus("const t = 0.25; ease(t, 0, 1, 0, 100)")
            .as_f64()
            .unwrap(),
        15.625,
        1e-12,
    );
    // Zoidium Quadratic easeIn (u^2) & easeOut (u*(2-u)): at 0.5 => 25 and 75.
    assert_near(
        eval_plus("easeIn(0.5, 0, 1, 0, 100)").as_f64().unwrap(),
        25.0,
        1e-12,
    );
    assert_near(
        eval_plus("easeOut(0.5, 0, 1, 0, 100)").as_f64().unwrap(),
        75.0,
        1e-12,
    );
    assert_near(
        eval_plus("easeIn(0.5, 10, 50)").as_f64().unwrap(),
        20.0,
        1e-12,
    );
    assert_near(
        eval_plus("easeOut(0.5, 10, 50)").as_f64().unwrap(),
        40.0,
        1e-12,
    );
    assert_near(eval_plus("easeIn(0.5)").as_f64().unwrap(), 0.25, 1e-12);
    assert_near(eval_plus("easeOut(0.5)").as_f64().unwrap(), 0.75, 1e-12);

    // Catmull-Rom passes through p1 at t=0 and p2 at t=1
    assert_near(
        eval_vanilla("catmullRom(0, 10, 20, 30, 0)")
            .as_f64()
            .unwrap(),
        10.0,
        1e-12,
    );
    assert_near(
        eval_vanilla("catmullRom(0, 10, 20, 30, 1)")
            .as_f64()
            .unwrap(),
        20.0,
        1e-12,
    );

    // Angle conversions & top-level Math globals
    assert_near(
        eval_plus("degreesToRadians(180)").as_f64().unwrap(),
        PI,
        1e-12,
    );
    assert_near(
        eval_plus("radiansToDegrees(PI)").as_f64().unwrap(),
        180.0,
        1e-12,
    );
    assert_near(
        eval_vanilla("sin(PI / 2) + Math.cos(0)").as_f64().unwrap(),
        2.0,
        1e-12,
    );

    // lookAt([0,0,0], [10,0,0]) -> yaw +PI/2 around Y
    let la_x = eval_plus("lookAt([0, 0, 0], [10, 0, 0])")
        .as_f64_vec()
        .unwrap();
    assert_near(la_x[0], 0.0, 1e-12);
    assert_near(la_x[1], FRAC_PI_2, 1e-12);
    assert_near(la_x[2], 0.0, 1e-12);

    // lookAt([0,0,0], [0,10,10]) -> pitch -PI/4 around X
    let la_yz = eval_plus("lookAt([0, 0, 0], [0, 10, 10])")
        .as_f64_vec()
        .unwrap();
    assert_near(la_yz[0], -FRAC_PI_4, 1e-12);
    assert_near(la_yz[1], 0.0, 1e-12);
    assert_near(la_yz[2], 0.0, 1e-12);

    // P0-6: Zoidium api.js:230 exact lookAt parity (always zero Z roll).
    let la_diag = eval_plus("lookAt([0, 0, 0], [1, 1, 1])")
        .as_f64_vec()
        .unwrap();
    assert_near(la_diag[0], (-1.0_f64).atan2(2.0_f64.sqrt()), 1e-12);
    assert_near(la_diag[1], FRAC_PI_4, 1e-12);
    assert_near(la_diag[2], 0.0, 1e-12);

    let la_back = eval_plus("lookAt([0, 0, 0], [1, 0, -1])")
        .as_f64_vec()
        .unwrap();
    assert_near(la_back[0], 0.0, 1e-12);
    assert_near(la_back[1], 3.0 * FRAC_PI_4, 1e-12);
    assert_near(la_back[2], 0.0, 1e-12);
}
