use super::*;

pub(crate) struct MockSceneContext {
    pub(crate) frame: f64,
    pub(crate) fps: f64,
}

impl ExprContext for MockSceneContext {
    fn frame(&self) -> f64 {
        self.frame
    }
    fn fps(&self) -> f64 {
        self.fps
    }
    fn value(&self) -> Value {
        // Linear motion: v(t) = 100 * t
        Value::Number(100.0 * self.time())
    }
    fn this_object_id(&self) -> Option<HandleId> {
        Some(HandleId::new("obj:hero"))
    }
    fn this_layer_id(&self) -> Option<HandleId> {
        Some(HandleId::new("layer:main"))
    }
    fn handle_name(&self, id: &HandleId) -> Option<String> {
        Some(id.0.clone())
    }
    fn property_value(&self, id: &HandleId) -> Result<Value, ExprError> {
        match id.as_str() {
            "thisProperty" => Ok(self.value()),
            "prop:scale" => Ok(Value::vec3(2.0, 3.0, 4.0)),
            "eff:glow:Radius" => Ok(Value::Number(24.0)),
            "layer:hero:Opacity" => Ok(Value::Number(0.75)),
            _ => Err(ExprError::NotFound(id.0.clone())),
        }
    }
    fn property_value_at_time(&self, id: &HandleId, seconds: f64) -> Result<Value, ExprError> {
        match id.as_str() {
            "thisProperty" => Ok(Value::Number(100.0 * seconds)),
            _ => self.property_value(id),
        }
    }
    fn property_num_keys(&self, id: &HandleId) -> usize {
        if id.as_str() == "thisProperty" { 2 } else { 0 }
    }
    fn property_key(
        &self,
        id: &HandleId,
        index_1based: usize,
    ) -> Result<KeyframeRecord, ExprError> {
        if id.as_str() == "thisProperty" {
            match index_1based {
                1 => Ok(KeyframeRecord {
                    index: 1,
                    time: 0.0,
                    value: Value::Number(0.0),
                }),
                2 => Ok(KeyframeRecord {
                    index: 2,
                    time: 2.0,
                    value: Value::Number(200.0),
                }),
                _ => Err(ExprError::RangeError("key out of range".into())),
            }
        } else {
            Err(ExprError::NotFound(id.0.clone()))
        }
    }
    fn layer(&self, query: &NameOrIndex) -> Result<HandleId, ExprError> {
        match query {
            NameOrIndex::Name(n) if n == "Hero" => Ok(HandleId::new("layer:hero")),
            NameOrIndex::Index(1) => Ok(HandleId::new("layer:hero")),
            _ => Err(ExprError::NotFound(format!("{query:?}"))),
        }
    }
    fn effect(&self, _owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
        if name == "Glow" {
            Ok(HandleId::new("eff:glow"))
        } else {
            Err(ExprError::NotFound(name.into()))
        }
    }
    fn effect_param(&self, effect_id: &HandleId, param: &str) -> Result<HandleId, ExprError> {
        Ok(HandleId::new(format!("{}:{param}", effect_id.as_str())))
    }
    fn property(&self, owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
        let prefix = owner.map_or("this", HandleId::as_str);
        Ok(HandleId::new(format!("{prefix}:{name}")))
    }
    fn prop(&self, path: &str) -> Result<HandleId, ExprError> {
        if path == "./Scale" {
            Ok(HandleId::new("prop:scale"))
        } else {
            Err(ExprError::NotFound(path.into()))
        }
    }
    fn control(&self, name: &str, _stable_id: Option<&str>) -> Result<Value, ExprError> {
        if name == "Intensity" {
            Ok(Value::Number(1.5))
        } else {
            Err(ExprError::NotFound(name.into()))
        }
    }
    fn to_world(&self, _owner: Option<&HandleId>, local: [f64; 3]) -> Result<[f64; 3], ExprError> {
        Ok([local[0] + 10.0, local[1] + 20.0, local[2] + 30.0])
    }
    fn from_world(
        &self,
        _owner: Option<&HandleId>,
        world: [f64; 3],
    ) -> Result<[f64; 3], ExprError> {
        Ok([world[0] - 10.0, world[1] - 20.0, world[2] - 30.0])
    }
    fn world_position(&self, _owner: Option<&HandleId>) -> Result<[f64; 3], ExprError> {
        Ok([10.0, 20.0, 30.0])
    }
    fn world_rotation(&self, _owner: Option<&HandleId>) -> Result<[f64; 3], ExprError> {
        Ok([0.0, FRAC_PI_2, 0.0])
    }
    fn to_screen(&self, _owner: Option<&HandleId>, local: [f64; 3]) -> Result<[f64; 3], ExprError> {
        Ok([960.0 + local[0], 540.0 - local[1], 0.25])
    }
}

#[test]
pub(crate) fn host_context_handles_prop_control_and_3d_space() {
    let ctx = MockSceneContext {
        frame: 30.0,
        fps: 30.0,
    };
    let cfg = EvalConfig::expressions_plus();

    assert_near(
        eval("thisProperty.value", &ctx, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        100.0,
        1e-9,
    );
    assert_near(
        eval("thisProperty.valueAtTime(1.5)", &ctx, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        150.0,
        1e-9,
    );
    assert_near(
        eval("thisProperty.velocity", &ctx, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        100.0,
        1e-6,
    );
    assert_near(
        eval("thisProperty.speed", &ctx, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        100.0,
        1e-6,
    );
    assert_eq!(
        eval("thisProperty.numKeys", &ctx, &cfg).unwrap(),
        Value::Number(2.0)
    );
    assert_eq!(
        eval("thisProperty.key(2).value", &ctx, &cfg).unwrap(),
        Value::Number(200.0)
    );
    assert_eq!(
        eval("thisProperty.nearestKey(1.8).index", &ctx, &cfg).unwrap(),
        Value::Number(2.0)
    );
    assert_near(
        eval("thisComp.frameDuration", &ctx, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        1.0 / 30.0,
        1e-12,
    );

    // prop(), control(), controls.*, effect()(), layer().property()
    assert_eq!(
        eval("prop('./Scale') * 2", &ctx, &cfg).unwrap(),
        Value::vec3(4.0, 6.0, 8.0)
    );
    assert_eq!(
        eval("control('Intensity')", &ctx, &cfg).unwrap(),
        Value::Number(1.5)
    );
    assert_eq!(
        eval("controls.Intensity", &ctx, &cfg).unwrap(),
        Value::Number(1.5)
    );
    assert_eq!(
        eval("controls['Intensity']", &ctx, &cfg).unwrap(),
        Value::Number(1.5)
    );
    assert_eq!(
        eval("effect('Glow')('Radius') + 6", &ctx, &cfg).unwrap(),
        Value::Number(30.0)
    );
    assert_eq!(
        eval("effect('Glow').param('Radius')", &ctx, &cfg).unwrap(),
        Value::Number(24.0)
    );
    assert_eq!(
        eval("effect('Glow').property('Radius').value", &ctx, &cfg).unwrap(),
        Value::Number(24.0)
    );
    assert_eq!(
        eval("layer('Hero')('Opacity')", &ctx, &cfg).unwrap(),
        Value::Number(0.75)
    );
    assert_eq!(
        eval("layer('Hero').param('Opacity')", &ctx, &cfg).unwrap(),
        Value::Number(0.75)
    );
    assert_eq!(
        eval("layer('Hero').property('Opacity').value", &ctx, &cfg).unwrap(),
        Value::Number(0.75)
    );
    assert_eq!(
        eval("layer(1).property('Opacity')", &ctx, &cfg).unwrap(),
        Value::Number(0.75)
    );

    // 3D world & screen helpers
    assert_eq!(
        eval("toWorld([1, 2, 3])", &ctx, &cfg).unwrap(),
        Value::vec3(11.0, 22.0, 33.0)
    );
    assert_eq!(
        eval("fromWorld([11, 22, 33])", &ctx, &cfg).unwrap(),
        Value::vec3(1.0, 2.0, 3.0)
    );
    assert_eq!(
        eval("worldPosition()", &ctx, &cfg).unwrap(),
        Value::vec3(10.0, 20.0, 30.0)
    );
    assert_eq!(
        eval("toScreen([10, 20, 0])", &ctx, &cfg).unwrap(),
        Value::vec3(970.0, 520.0, 0.25)
    );
}

#[test]
pub(crate) fn security_rejections_and_mode_enforcement() {
    let forbidden_samples = [
        "class Evil {}",
        "import x from 'y'",
        "async () => 1",
        "await 1",
        "eval('1 + 1')",
        "Function('return 1')()",
        "new Function('return 1')",
        "this.x",
        "window.location",
        "globalThis.foo",
        "document.cookie",
        "Date.now()",
        "new Date()",
        "Math.random()",
        "Math['random']()",
        "with ({}) {}",
        "debugger",
    ];
    for sample in forbidden_samples {
        let err = compile(sample, ExprMode::ExpressionsPlus).unwrap_err();
        assert!(
            matches!(err, ExprError::Forbidden(_)),
            "expected Forbidden for `{sample}`, got {err:?}"
        );
    }

    // Dynamic `Math["ran" + "dom"]` blocked at runtime too
    let dyn_err = eval(
        "const k = 'ran' + 'dom'; Math[k]()",
        &BasicContext::default(),
        &EvalConfig::expressions_plus(),
    )
    .unwrap_err();
    assert!(matches!(dyn_err, ExprError::Forbidden(_)));

    // Vanilla CM3 mode rejects Expressions+ syntax and unknown free identifiers
    for expr in [
        "let x = 1; x",
        "const x = 1; x",
        "x => x + 1",
        "function f() { return 1; }",
        "throw 'err'",
        "`hello ${frame}`",
        "value?.x",
    ] {
        let err = compile(expr, ExprMode::VanillaCm3).unwrap_err();
        assert!(
            matches!(err, ExprError::ModeError { .. }),
            "expected ModeError in VanillaCm3 for `{expr}`, got {err:?}"
        );
    }

    let ref_err = compile("unknownIdent + 1", ExprMode::VanillaCm3).unwrap_err();
    assert!(matches!(ref_err, ExprError::ReferenceError(_)));
}

#[test]
pub(crate) fn static_cacheability_analysis() {
    let cacheable_samples = [
        "sin(time) * 10 + value",
        "seedRandom(7, false); random(0, 100)",
        "wiggle(2, 10, 3, 0.5, frame)",
        "prop('/Layer/Obj/Pos') + [1, 2, 3]",
        "let a = [1, 2]; a.push(3); a[0] = 9; a",
        "let obj = { x: 1 }; obj.y = 2; delete obj.x; obj.y",
    ];
    for sample in cacheable_samples {
        let compiled = compile(sample, ExprMode::ExpressionsPlus).unwrap();
        assert!(
            compiled.is_cacheable(),
            "expected `{sample}` to be cacheable"
        );
    }

    let non_cacheable_samples = [
        "properties.x = 1",
        "value[0] = 5",
        "value.push(1)",
        "delete properties.x",
        "const p = properties.__proto__; p",
        "const c = value.constructor; c",
        "const pr = value.prototype; pr",
        "Object.assign(properties, { a: 1 })",
    ];
    for sample in non_cacheable_samples {
        let compiled = compile(sample, ExprMode::ExpressionsPlus).unwrap();
        assert!(
            !compiled.is_cacheable(),
            "expected `{sample}` to be non-cacheable"
        );
    }
}

#[test]
pub(crate) fn hostile_deep_nesting_and_cyclic_arrays_do_not_overflow_host_stack() {
    // Deep unary recursion (`!!!!...1`) must hit RecursionLimitExceeded cleanly.
    let deep_unary = format!("{}1", "!".repeat(400));
    assert!(matches!(
        compile(&deep_unary, ExprMode::ExpressionsPlus),
        Err(ExprError::RecursionLimitExceeded { .. })
    ));

    // Deep right-associative exponentiation (`2 ** 2 ** ...`) must hit RecursionLimitExceeded.
    let deep_pow = vec!["2"; 400].join(" ** ");
    assert!(matches!(
        compile(&deep_pow, ExprMode::ExpressionsPlus),
        Err(ExprError::RecursionLimitExceeded { .. })
    ));

    // Deep left-skewed binary chain (`1 + 1 + ...`) must hit RecursionLimitExceeded.
    let deep_add = vec!["1"; 400].join(" + ");
    assert!(matches!(
        compile(&deep_add, ExprMode::ExpressionsPlus),
        Err(ExprError::RecursionLimitExceeded { .. })
    ));

    // Deep nested destructuring patterns must hit RecursionLimitExceeded cleanly.
    let deep_destructure = format!("let {}x{} = 1", "[".repeat(200), "]".repeat(200));
    assert!(matches!(
        compile(&deep_destructure, ExprMode::ExpressionsPlus),
        Err(ExprError::RecursionLimitExceeded { .. })
    ));

    // Self-referential array stringification and join must terminate cleanly (ECMAScript yields "").
    let cyclic_str = eval_plus("let a = [1]; a.push(a); String(a)");
    assert_eq!(cyclic_str, Value::String("1,".to_string()));

    let cyclic_join = eval_plus("let a = [2]; a[1] = a; a.join('-')");
    assert_eq!(cyclic_join, Value::String("2-".to_string()));
}
