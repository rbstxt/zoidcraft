use super::*;

#[test]
pub(crate) fn zoidium_p7_methods_handles_velocity_and_meta_identity_parity() {
    // P1-4: `methods` global in both Vanilla CM3 and Expressions+.
    let ctx_f = BasicContext {
        frame: 12.0,
        ..Default::default()
    };
    assert_eq!(
        eval(
            "var helper = methods.random; helper(frame)",
            &ctx_f,
            &EvalConfig::vanilla()
        )
        .unwrap(),
        Value::Number(builtins::cm3_random(12.0))
    );
    assert_eq!(
        eval(
            "var helper = methods.random; helper(frame)",
            &ctx_f,
            &EvalConfig::expressions_plus()
        )
        .unwrap(),
        Value::Number(builtins::cm3_random(12.0))
    );

    // P2-4: `fps` and `value` are gated to Expressions+ (rejected in Vanilla CM3).
    assert!(matches!(
        compile("fps", ExprMode::VanillaCm3),
        Err(ExprError::ReferenceError(_))
    ));
    assert!(matches!(
        compile("value", ExprMode::VanillaCm3),
        Err(ExprError::ReferenceError(_))
    ));

    // P2-4: read-only constructor/__proto__ identity preserved while calling Function ctor is blocked.
    assert_eq!(
        eval_plus(r#"var key = "con" + "structor"; [1,2,3][key] === [4][key] ? 23 : 0"#),
        Value::Number(23.0)
    );
    assert_eq!(
        eval_plus("sin.constructor === [].constructor.constructor ? 9 : 0"),
        Value::Number(9.0)
    );
    assert_eq!(
        eval_plus(r#"var p = "__proto__"; [1][p] === [2][p]"#),
        Value::Bool(true)
    );
    assert_eq!(
        eval_plus("var f = sin.constructor; [f].indexOf(f)"),
        Value::Number(0.0)
    );
    for bad in [
        r#"sin.constructor("return 29")()"#,
        r#"var F = sin.constructor; F("return 29")()"#,
        r#"sin.constructor.call(null, "return 29")()"#,
        r#"sin.constructor?.("return 29")"#,
    ] {
        let err = eval(
            bad,
            &BasicContext::default(),
            &EvalConfig::expressions_plus(),
        )
        .expect_err(&format!("expected Forbidden for `{bad}`"));
        assert!(
            matches!(err, ExprError::Forbidden(_)),
            "expected Forbidden for `{bad}`, got {err:?}"
        );
    }

    // P1-5 & P0-7: `thisComp.property("Resolution").value`, `thisObject.parent(2)`,
    // callable handles, `.content()`, and `velocity`/`speed` at local frame (ignoring remapped `time`).
    struct RemappedSceneCtx;
    impl ExprContext for RemappedSceneCtx {
        fn frame(&self) -> f64 {
            30.0 // local frame 30 @ 30fps => t = 1.0s
        }
        fn time(&self) -> f64 {
            99.0 // time-remapped clip; velocity MUST still sample around frame/fps = 1.0s!
        }
        fn fps(&self) -> f64 {
            30.0
        }
        fn value(&self) -> Value {
            Value::Number(10.0)
        }
        fn property_address(&self) -> Option<String> {
            Some("seq.clip.layer.pos".to_string())
        }
        fn this_object_id(&self) -> Option<HandleId> {
            Some(HandleId::new("layer:scene"))
        }
        fn this_clip_id(&self) -> Option<HandleId> {
            Some(HandleId::new("clip:0"))
        }
        fn this_sequence_id(&self) -> Option<HandleId> {
            Some(HandleId::new("seq:0"))
        }
        fn handle_name(&self, id: &HandleId) -> Option<String> {
            match id.as_str() {
                "layer:scene" => Some("Scene".into()),
                "seq:0" => Some("MainSeq".into()),
                "content:shape" => Some("Star".into()),
                _ => Some(String::new()),
            }
        }
        fn parent_of(&self, id: &HandleId, levels: usize) -> Result<Option<HandleRef>, ExprError> {
            match (id.as_str(), levels) {
                ("layer:scene", 1) => Ok(Some(HandleRef::Clip(HandleId::new("clip:0")))),
                ("layer:scene", 2) | ("clip:0", 1) => Ok(Some(HandleRef::Sequence)),
                _ => Ok(None),
            }
        }
        fn property(&self, owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
            match (owner.map(HandleId::as_str), name) {
                (Some("seq:0"), "Resolution") => Ok(HandleId::new("seq:res")),
                (Some("layer:scene"), "Position") => Ok(HandleId::new("layer:pos")),
                _ => Err(ExprError::NotFound(name.into())),
            }
        }
        fn content(&self, _owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
            if name == "Star" {
                Ok(HandleId::new("content:shape"))
            } else {
                Err(ExprError::NotFound(name.into()))
            }
        }
        fn property_value(&self, id: &HandleId) -> Result<Value, ExprError> {
            match id.as_str() {
                "thisProperty" => Ok(self.value()),
                "seq:res" => Ok(Value::vec2(1920.0, 1080.0)),
                "layer:pos" => Ok(Value::vec3(1.0, 2.0, 3.0)),
                _ => Err(ExprError::NotFound(id.0.clone())),
            }
        }
        fn property_value_at_time(&self, id: &HandleId, seconds: f64) -> Result<Value, ExprError> {
            if id.as_str() == "thisProperty" {
                // Quadratic motion v(t) = 10 * t^2 -> exact derivative at t=1.0 is 20.0.
                Ok(Value::Number(10.0 * seconds * seconds))
            } else {
                self.property_value(id)
            }
        }
    }

    let cfg = EvalConfig::expressions_plus();
    assert_eq!(
        eval(
            "thisComp.property('Resolution').value",
            &RemappedSceneCtx,
            &cfg
        )
        .unwrap(),
        Value::vec2(1920.0, 1080.0)
    );
    assert_eq!(
        eval("thisComp('Resolution')", &RemappedSceneCtx, &cfg).unwrap(),
        Value::vec2(1920.0, 1080.0)
    );
    assert_eq!(
        eval("thisComp.param('Resolution')", &RemappedSceneCtx, &cfg).unwrap(),
        Value::vec2(1920.0, 1080.0)
    );
    assert_eq!(
        eval(
            "thisObject.parent(2) === thisSequence",
            &RemappedSceneCtx,
            &cfg
        )
        .unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        eval(
            "const p = thisObject.parent; p(2) === thisComp",
            &RemappedSceneCtx,
            &cfg
        )
        .unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        eval("thisObject.content('Star').name", &RemappedSceneCtx, &cfg).unwrap(),
        Value::String("Star".into())
    );
    assert_near(
        eval("thisObject.frameDuration", &RemappedSceneCtx, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        1.0 / 30.0,
        1e-12,
    );
    // Velocity differentiates at local frame/fps = 1.0s (not remapped time = 99s!) with dt = 0.01s:
    // (10*(1.01)^2 - 10*(0.99)^2) / 0.02 = 20.0.
    assert_near(
        eval("thisProperty.velocity", &RemappedSceneCtx, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        20.0,
        1e-10,
    );
    // Wiggle uses `property_address()` seed rather than `seedRandom`.
    let expected_seed = builtins::property_seed(Some("seq.clip.layer.pos"));
    let expected_wig = builtins::eval_wiggle(
        &Value::Number(10.0),
        1.0,
        &Value::Number(1.0),
        2,
        0.45,
        30.0,
        expected_seed,
    );
    assert_eq!(
        eval("wiggle()", &RemappedSceneCtx, &cfg).unwrap(),
        expected_wig
    );
}

#[test]
pub(crate) fn expr_cache_fallback_value_skip_binary_search_and_static_builtins() {
    use std::cell::Cell;

    // 1. Thread-local EXPR_CACHE separates modes and enforces capacity cap.
    let mut local_cache = ExprCache::default();
    let c_plus = Rc::new(compile("1 + 2", ExprMode::ExpressionsPlus).unwrap());
    let c_van = Rc::new(compile("1 + 2", ExprMode::VanillaCm3).unwrap());
    local_cache.insert(ExprMode::ExpressionsPlus, "1 + 2", Rc::clone(&c_plus));
    local_cache.insert(ExprMode::VanillaCm3, "1 + 2", Rc::clone(&c_van));
    assert_eq!(
        local_cache
            .get(ExprMode::ExpressionsPlus, "1 + 2")
            .unwrap()
            .mode(),
        ExprMode::ExpressionsPlus
    );
    assert_eq!(
        local_cache
            .get(ExprMode::VanillaCm3, "1 + 2")
            .unwrap()
            .mode(),
        ExprMode::VanillaCm3
    );
    for i in 0..(EXPR_CACHE_CAP + 32) {
        local_cache.insert(
            ExprMode::ExpressionsPlus,
            &format!("k{i}"),
            Rc::clone(&c_plus),
        );
    }
    assert_eq!(local_cache.len, EXPR_CACHE_CAP);
    assert!(
        local_cache
            .get(ExprMode::ExpressionsPlus, "1 + 2")
            .is_none()
    );

    // 2. evaluate_with_fallback avoids calling ctx.value() when result is finite.
    struct CountingCtx {
        value_calls: Cell<usize>,
        key_calls: Cell<usize>,
    }
    impl ExprContext for CountingCtx {
        fn value(&self) -> Value {
            self.value_calls.set(self.value_calls.get() + 1);
            Value::Number(99.0)
        }
        fn property_num_keys(&self, _id: &HandleId) -> usize {
            128
        }
        fn property_key(
            &self,
            _id: &HandleId,
            index_1based: usize,
        ) -> Result<KeyframeRecord, ExprError> {
            self.key_calls.set(self.key_calls.get() + 1);
            Ok(KeyframeRecord {
                index: index_1based,
                time: (index_1based as f64) * 0.5,
                value: Value::Number(index_1based as f64),
            })
        }
    }

    let ctx = CountingCtx {
        value_calls: Cell::new(0),
        key_calls: Cell::new(0),
    };
    let cfg = EvalConfig::expressions_plus();
    let ok_res = eval_with_fallback("sin(0) + 42", &ctx, &cfg);
    assert_eq!(ok_res.error, None);
    assert_eq!(ok_res.value, Value::Number(42.0));
    assert_eq!(
        ctx.value_calls.get(),
        0,
        "finite result must not fetch ctx.value()"
    );

    let nan_res = eval_with_fallback("0 / 0", &ctx, &cfg);
    assert!(nan_res.error.is_some());
    assert_eq!(nan_res.value, Value::Number(99.0));
    assert_eq!(ctx.value_calls.get(), 1);

    // 3. property_nearest_key uses O(log N) binary search with earlier-key tie breaking.
    let pid = HandleId::new("thisProperty");
    ctx.key_calls.set(0);
    let k_mid = ctx.property_nearest_key(&pid, 32.0).unwrap();
    assert_eq!(k_mid.index, 64);
    assert!(
        ctx.key_calls.get() <= 16,
        "expected O(log N) key lookups, got {}",
        ctx.key_calls.get()
    );
    // Equidistant between key 10 (t=5.0) and key 11 (t=5.5) -> earlier key 10 wins.
    let k_tie = ctx.property_nearest_key(&pid, 5.25).unwrap();
    assert_eq!(k_tie.index, 10);
    assert_eq!(ctx.property_nearest_key(&pid, -10.0).unwrap().index, 1);
    assert_eq!(ctx.property_nearest_key(&pid, 999.0).unwrap().index, 128);
    assert_eq!(ctx.property_nearest_key(&pid, f64::NAN).unwrap().index, 1);

    // 4. Static builtin identity, Math stack/spill arg counts, and case-insensitive cm3_ease.
    assert_eq!(eval_plus("Math.sin === sin"), Value::Bool(true));
    assert_eq!(eval_plus("Math.max(1, 5, 3, 2)"), Value::Number(5.0));
    assert_eq!(eval_plus("Math.max(1, 5, 3, 2, 9, 4)"), Value::Number(9.0));
    assert_near(
        builtins::cm3_ease(0.5, "QUADRATIC", "INOUT").unwrap(),
        0.5,
        1e-12,
    );
    assert_near(
        builtins::cm3_ease(0.5, "Cubic", "OutIn").unwrap(),
        0.5,
        1e-12,
    );
    assert_near(
        builtins::cm3_ease(0.37, "LiNeAr", "anything").unwrap(),
        0.37,
        1e-12,
    );
}

#[test]
pub(crate) fn js_namespace_builtins_complete_and_edge_cases() {
    // Number.isSafeInteger
    assert_eq!(eval_plus("Number.isSafeInteger(42)"), Value::Bool(true));
    assert_eq!(
        eval_plus("Number.isSafeInteger(9007199254740991)"),
        Value::Bool(true)
    );
    assert_eq!(
        eval_plus("Number.isSafeInteger(-9007199254740991)"),
        Value::Bool(true)
    );
    assert_eq!(
        eval_plus("Number.isSafeInteger(9007199254740992)"),
        Value::Bool(false)
    );
    assert_eq!(eval_plus("Number.isSafeInteger(1.5)"), Value::Bool(false));
    assert_eq!(eval_plus("Number.isSafeInteger('42')"), Value::Bool(false));
    assert_eq!(eval_plus("Number.isSafeInteger(NaN)"), Value::Bool(false));
    assert_eq!(
        eval_plus("Number.isSafeInteger(Infinity)"),
        Value::Bool(false)
    );
    assert_eq!(eval_plus("Number.isSafeInteger?.(10)"), Value::Bool(true));

    // Array.of
    assert_eq!(eval_plus("Array.of()"), Value::Array(vec![]));
    assert_eq!(
        eval_plus("Array.of(7)"),
        Value::Array(vec![Value::Number(7.0)])
    );
    assert_eq!(
        eval_plus("Array.of(1, 'two', true)"),
        Value::Array(vec![
            Value::Number(1.0),
            Value::String("two".into()),
            Value::Bool(true),
        ])
    );
    assert_eq!(eval_plus("Array.of?.(3, 4)"), Value::vec2(3.0, 4.0));

    // String.fromCodePoint
    assert_eq!(
        eval_plus("String.fromCodePoint(65, 66, 67)"),
        Value::String("ABC".into())
    );
    assert_eq!(
        eval_plus("String.fromCodePoint(0x1F600)"),
        Value::String("\u{1F600}".into())
    );
    assert_eq!(
        eval_plus("String.fromCodePoint()"),
        Value::String(String::new())
    );
    assert!(matches!(
        eval(
            "String.fromCodePoint(-1)",
            &BasicContext::default(),
            &EvalConfig::expressions_plus()
        ),
        Err(ExprError::RangeError(_))
    ));
    assert!(matches!(
        eval(
            "String.fromCodePoint(0x110000)",
            &BasicContext::default(),
            &EvalConfig::expressions_plus()
        ),
        Err(ExprError::RangeError(_))
    ));
    assert!(matches!(
        eval(
            "String.fromCodePoint(1.5)",
            &BasicContext::default(),
            &EvalConfig::expressions_plus()
        ),
        Err(ExprError::RangeError(_))
    ));

    // Object.fromEntries
    assert_eq!(
        eval_plus("const o = Object.fromEntries([['a', 1], ['b', 2]]); o.a + o.b"),
        Value::Number(3.0)
    );
    assert_eq!(
        eval_plus("Object.fromEntries(Object.entries({ x: 10, y: 20 })).y"),
        Value::Number(20.0)
    );

    // Object.hasOwn
    assert_eq!(
        eval_plus("Object.hasOwn({ a: 1, b: undefined }, 'a')"),
        Value::Bool(true)
    );
    assert_eq!(
        eval_plus("Object.hasOwn({ a: 1, b: undefined }, 'b')"),
        Value::Bool(true)
    );
    assert_eq!(
        eval_plus("Object.hasOwn({ a: 1 }, 'c')"),
        Value::Bool(false)
    );
    assert_eq!(eval_plus("Object.hasOwn([10, 20], 1)"), Value::Bool(true));
    assert_eq!(eval_plus("Object.hasOwn([10, 20], 5)"), Value::Bool(false));

    // Object.is (NaN == NaN, +0 != -0)
    assert_eq!(eval_plus("Object.is(NaN, NaN)"), Value::Bool(true));
    assert_eq!(eval_plus("Object.is(0, -0)"), Value::Bool(false));
    assert_eq!(eval_plus("Object.is(-0, -0)"), Value::Bool(true));
    assert_eq!(eval_plus("Object.is(0, 0)"), Value::Bool(true));
    assert_eq!(eval_plus("Object.is(42, 42)"), Value::Bool(true));
    assert_eq!(eval_plus("Object.is('x', 'x')"), Value::Bool(true));
    assert_eq!(eval_plus("Object.is(null, undefined)"), Value::Bool(false));

    // Object.freeze
    assert_eq!(
        eval_plus("const o = { k: 99 }; const f = Object.freeze(o); f === o && f.k === 99"),
        Value::Bool(true)
    );

    // Object.create
    assert_eq!(
        eval_plus(
            "const base = { a: 5, b: 6 }; const c = Object.create(base); c.b = 10; base.b * 100 + c.a + c.b"
        ),
        Value::Number(615.0)
    );
    assert_eq!(
        eval_plus("const empty = Object.create(null); Object.keys(empty).length"),
        Value::Number(0.0)
    );
}

#[test]
pub(crate) fn array_prototype_splice_sort_and_copy_within() {
    // splice: in-place mutation + returns removed elements
    assert_eq!(
        eval_plus(
            "let a = [1, 2, 3, 4, 5]; const removed = a.splice(1, 2, 20, 30, 40); [removed, a]"
        ),
        Value::Array(vec![
            Value::vec2(2.0, 3.0),
            Value::from_f64_slice(&[1.0, 20.0, 30.0, 40.0, 4.0, 5.0]),
        ])
    );
    // splice with negative start and omitted deleteCount
    assert_eq!(
        eval_plus("let a = [10, 20, 30, 40]; const r = a.splice(-2); [r, a]"),
        Value::Array(vec![Value::vec2(30.0, 40.0), Value::vec2(10.0, 20.0)])
    );

    // sort: default lexicographical string order (10 before 2!) and undefined last
    assert_eq!(
        eval_plus("let a = [10, 2, 1, 20]; a.sort(); a"),
        Value::from_f64_slice(&[1.0, 10.0, 2.0, 20.0])
    );
    assert_eq!(
        eval_plus("let a = [3, undefined, 1, 2]; a.sort((x, y) => x - y); a"),
        Value::Array(vec![
            Value::Number(1.0),
            Value::Number(2.0),
            Value::Number(3.0),
            Value::Undefined,
        ])
    );
    // sort: custom comparator + in-place return reference + stability
    assert_eq!(
        eval_plus(
            "const items = [{k: 2, v: 'a'}, {k: 1, v: 'b'}, {k: 2, v: 'c'}]; const ret = items.sort((x, y) => x.k - y.k); ret === items && items.map(i => i.v).join(',')"
        ),
        Value::String("b,a,c".into())
    );

    // copyWithin: overlapping forward/backward and negative indices
    assert_eq!(
        eval_plus("let a = [1, 2, 3, 4, 5]; a.copyWithin(0, 3); a"),
        Value::from_f64_slice(&[4.0, 5.0, 3.0, 4.0, 5.0])
    );
    assert_eq!(
        eval_plus("let a = [1, 2, 3, 4, 5]; a.copyWithin(1, 0, 3); a"),
        Value::from_f64_slice(&[1.0, 1.0, 2.0, 3.0, 5.0])
    );
    assert_eq!(
        eval_plus("let a = [1, 2, 3, 4, 5]; a.copyWithin(-2, -3, -1); a"),
        Value::from_f64_slice(&[1.0, 2.0, 3.0, 3.0, 4.0])
    );
}
