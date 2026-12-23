use super::*;

#[test]
pub(crate) fn seed_random_affects_wiggle_and_gauss_random_and_noise_is_smooth() {
    let cfg = EvalConfig::expressions_plus();
    let ctx_f10 = BasicContext {
        frame: 10.0,
        value: Value::Number(50.0),
        ..Default::default()
    };
    let ctx_f20 = BasicContext {
        frame: 20.0,
        value: Value::Number(50.0),
        ..Default::default()
    };

    // seedRandom changes wiggle output deterministically
    let w_seed1 = eval("seedRandom(11, true); wiggle(2, 10)", &ctx_f10, &cfg).unwrap();
    let w_seed1_repeat = eval("seedRandom(11, true); wiggle(2, 10)", &ctx_f10, &cfg).unwrap();
    let w_seed2 = eval("seedRandom(99, true); wiggle(2, 10)", &ctx_f10, &cfg).unwrap();
    assert_eq!(w_seed1, w_seed1_repeat);
    assert_ne!(w_seed1, w_seed2);

    // seedRandom affects gaussRandom (both 0-arg and seeded, respecting timeless)
    let g_t1 = eval("seedRandom(42, true); gaussRandom()", &ctx_f10, &cfg).unwrap();
    let g_t2 = eval("seedRandom(42, true); gaussRandom()", &ctx_f20, &cfg).unwrap();
    let g_other = eval("seedRandom(77, true); gaussRandom()", &ctx_f10, &cfg).unwrap();
    assert_eq!(g_t1, g_t2);
    assert_ne!(g_t1, g_other);

    let g_var1 = eval("seedRandom(42, false); gaussRandom()", &ctx_f10, &cfg).unwrap();
    let g_var2 = eval("seedRandom(42, false); gaussRandom()", &ctx_f20, &cfg).unwrap();
    assert_ne!(g_var1, g_var2);

    // noise(x), noise([x, y]), noise([x, y, z]): deterministic, bounded in [-1, 1], smooth
    let n1a = eval_plus("noise(1.25)").as_f64().unwrap();
    let n1b = eval_plus("noise(1.25)").as_f64().unwrap();
    let n1_near = eval_plus("noise(1.26)").as_f64().unwrap();
    let n1_far = eval_plus("noise(4.75)").as_f64().unwrap();
    assert_near(n1a, n1b, 0.0);
    assert!((-1.0..=1.0).contains(&n1a));
    assert!((n1a - n1_near).abs() < 0.1, "1D noise should be smooth");
    assert_ne!(n1a, n1_far);

    let n2 = eval_plus("noise([1.5, 2.5])").as_f64().unwrap();
    let n2_other = eval_plus("noise([3.5, 0.25])").as_f64().unwrap();
    assert!((-1.0..=1.0).contains(&n2));
    assert_ne!(n2, n2_other);

    let n3 = eval_plus("noise([1.1, 2.2, 3.3])").as_f64().unwrap();
    let n3_other = eval_plus("noise([5.4, 6.5, 7.6])").as_f64().unwrap();
    assert!((-1.0..=1.0).contains(&n3));
    assert_ne!(n3, n3_other);
}

pub(crate) struct MotionExprTestCtx {
    pub(crate) frame: f64,
    pub(crate) fps: f64,
    pub(crate) camera_pos: [f64; 3],
    pub(crate) target_pos: [f64; 3],
}

impl MotionExprTestCtx {
    // Piecewise linear keyframed curve:
    //   key 1: t = 1.0, v = 10.0
    //   key 2: t = 2.0, v = 30.0
    //   key 3: t = 3.0, v = 40.0
    pub(crate) fn sample_scalar(t: f64) -> f64 {
        if t <= 1.0 {
            10.0
        } else if t <= 2.0 {
            10.0 + (t - 1.0) * 20.0
        } else if t <= 3.0 {
            30.0 + (t - 2.0) * 10.0
        } else {
            40.0
        }
    }
}

impl ExprContext for MotionExprTestCtx {
    fn frame(&self) -> f64 {
        self.frame
    }
    fn fps(&self) -> f64 {
        self.fps
    }
    fn value(&self) -> Value {
        Value::Number(Self::sample_scalar(self.time()))
    }
    fn property_value(&self, id: &HandleId) -> Result<Value, ExprError> {
        match id.as_str() {
            "thisProperty" => Ok(self.value()),
            _ => Err(ExprError::NotFound(id.0.clone())),
        }
    }
    fn property_value_at_time(&self, id: &HandleId, seconds: f64) -> Result<Value, ExprError> {
        match id.as_str() {
            "thisProperty" => Ok(Value::Number(Self::sample_scalar(seconds))),
            _ => Err(ExprError::NotFound(id.0.clone())),
        }
    }
    fn property_num_keys(&self, id: &HandleId) -> usize {
        if id.as_str() == "thisProperty" { 3 } else { 0 }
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
                    time: 1.0,
                    value: Value::Number(10.0),
                }),
                2 => Ok(KeyframeRecord {
                    index: 2,
                    time: 2.0,
                    value: Value::Number(30.0),
                }),
                3 => Ok(KeyframeRecord {
                    index: 3,
                    time: 3.0,
                    value: Value::Number(40.0),
                }),
                _ => Err(ExprError::RangeError("key out of range".into())),
            }
        } else {
            Err(ExprError::NotFound(id.0.clone()))
        }
    }
    fn object(&self, _owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
        if name == "HeroTarget" {
            Ok(HandleId::new("obj:hero_target"))
        } else {
            Err(ExprError::NotFound(name.into()))
        }
    }
    fn world_position(&self, owner: Option<&HandleId>) -> Result<[f64; 3], ExprError> {
        match owner.map(HandleId::as_str) {
            None => Ok(self.camera_pos),
            Some("obj:hero_target") => Ok(self.target_pos),
            Some(other) => Err(ExprError::NotFound(other.into())),
        }
    }
    fn audio_level(&self, seconds: f64) -> f64 {
        (seconds * 0.25).clamp(0.0, 1.0)
    }
    fn audio_band(&self, band_or_freq: &Value, seconds: f64) -> f64 {
        match band_or_freq.to_js_string().as_str() {
            "bass" => 0.8 + seconds * 0.01,
            "120" => 0.45,
            _ => 0.0,
        }
    }
}

#[test]
pub(crate) fn posterize_time_loop_in_out_smooth_wiggle_focus_and_audio() {
    let cfg = EvalConfig::expressions_plus();

    // 1. posterizeTime(fps): quantizes time, frame, and thisProperty.value
    let ctx_p = MotionExprTestCtx {
        frame: 44.0, // time = 44/30 = 1.4666...s
        fps: 30.0,
        camera_pos: [0.0, 0.0, 10.0],
        target_pos: [3.0, 4.0, 10.0],
    };
    // posterizeTime(5) => floor(1.4666 * 5) / 5 = 7 / 5 = 1.4s; frame = 42.0; value(1.4) = 18.0
    let post = eval(
        "posterizeTime(5); [time, frame, thisProperty.value]",
        &ctx_p,
        &cfg,
    )
    .unwrap()
    .as_f64_vec()
    .unwrap();
    assert_near(post[0], 1.4, 1e-12);
    assert_near(post[1], 42.0, 1e-12);
    assert_near(post[2], 18.0, 1e-12);

    // 2. loopOut: all 4 modes at t = 3.5s (past last key at t=3.0, duration=2.0, keys 1..3)
    let ctx_out = MotionExprTestCtx {
        frame: 105.0, // t = 3.5s
        fps: 30.0,
        camera_pos: [0.0, 0.0, 0.0],
        target_pos: [0.0, 0.0, 0.0],
    };
    // cycle: t=3.5 wraps to t=1.5 => value(1.5) = 20.0
    assert_near(
        eval("loopOut('cycle')", &ctx_out, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        20.0,
        1e-9,
    );
    // cycle with numKeyframes=1 (last segment t=2..3, duration=1): t=3.5 -> t=2.5 => 35.0
    assert_near(
        eval("thisProperty.loopOut('cycle', 1)", &ctx_out, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        35.0,
        1e-9,
    );
    // pingpong: elapsed=0.5 backward from t=3.0 => t=2.5 => value(2.5) = 35.0
    assert_near(
        eval("loopOut('pingpong')", &ctx_out, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        35.0,
        1e-9,
    );
    // offset: 1 cycle + delta(40 - 10 = 30) + value(1.5)=20 => 50.0
    assert_near(
        eval("loopOut('offset')", &ctx_out, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        50.0,
        1e-9,
    );
    // continue: incoming slope at t=3.0 is (40 - 30)/1 = 10/s => 40 + 10 * 0.5 = 45.0
    assert_near(
        eval("loopOut('continue')", &ctx_out, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        45.0,
        1e-6,
    );

    // 3. loopIn: all 4 modes at t = 0.5s (before first key at t=1.0)
    let ctx_in = MotionExprTestCtx {
        frame: 15.0, // t = 0.5s
        fps: 30.0,
        camera_pos: [0.0, 0.0, 0.0],
        target_pos: [0.0, 0.0, 0.0],
    };
    // cycle: t=0.5 wraps to t=2.5 => value(2.5) = 35.0
    assert_near(
        eval("loopIn('cycle')", &ctx_in, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        35.0,
        1e-9,
    );
    // pingpong: before=0.5 reflects forward from t=1.0 => t=1.5 => value(1.5) = 20.0
    assert_near(
        eval("thisProperty.loopIn('pingpong')", &ctx_in, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        20.0,
        1e-9,
    );
    // offset: cycles=-1, offset_t=1.5 -> value(2.5)=35.0 + (-1)*(40-10) = 5.0
    assert_near(
        eval("loopIn('offset')", &ctx_in, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        5.0,
        1e-9,
    );
    // continue: outgoing slope at t=1.0 is (30-10)/1 = 20/s => 10 + 20 * (-0.5) = 0.0
    assert_near(
        eval("loopIn('continue')", &ctx_in, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        0.0,
        1e-6,
    );

    // 4. smooth(width, samples, t): global & thisProperty
    let ctx_mid = MotionExprTestCtx {
        frame: 45.0, // t = 1.5s (strictly inside linear segment 1..2 where v = 10 + 20*(t-1))
        fps: 30.0,
        camera_pos: [0.0, 0.0, 10.0],
        target_pos: [3.0, 4.0, 10.0],
    };
    // Linear segment centered at 1.5s => exact average is 20.0
    assert_near(
        eval("smooth(0.4, 5)", &ctx_mid, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        20.0,
        1e-9,
    );
    // Around corner at t=2.0s with width=0.4, samples=5:
    // samples at 1.8(26), 1.9(28), 2.0(30), 2.1(31), 2.2(32) => avg = 147 / 5 = 29.4
    assert_near(
        eval("thisProperty.smooth(0.4, 5, 2.0)", &ctx_mid, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        29.4,
        1e-9,
    );

    // 5. thisProperty.wiggle anchored at thisProperty's value at t
    assert_near(
        eval("thisProperty.wiggle(2, 0, 1, 0.5, 2.5)", &ctx_mid, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        35.0,
        1e-9,
    );
    let pw = eval("thisProperty.wiggle(2, 4, 2, 0.45, 2.5)", &ctx_mid, &cfg)
        .unwrap()
        .as_f64()
        .unwrap();
    assert!((pw - 35.0).abs() <= 4.0 + 1e-9);

    // 6. focusDistanceTo(target): named object, Vec3, handle, missing fallback
    assert_near(
        eval("focusDistanceTo('HeroTarget')", &ctx_mid, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        5.0,
        1e-9,
    );
    assert_near(
        eval("focusDistanceTo([0, 0, 22])", &ctx_mid, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        12.0,
        1e-9,
    );
    assert_near(
        eval("focusDistanceTo(object('HeroTarget'))", &ctx_mid, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        5.0,
        1e-9,
    );
    assert_near(
        eval("focusDistanceTo('DoesNotExist')", &ctx_mid, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        0.0,
        1e-9,
    );

    // 7. audio(bandOrFreq) and audioLevel(time?)
    assert_near(
        eval("audioLevel()", &ctx_mid, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        0.375,
        1e-9,
    );
    assert_near(
        eval("audioLevel(2.0)", &ctx_mid, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        0.5,
        1e-9,
    );
    assert_near(
        eval("audio('bass')", &ctx_mid, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        0.815,
        1e-9,
    );
    assert_near(
        eval("audio(120)", &ctx_mid, &cfg)
            .unwrap()
            .as_f64()
            .unwrap(),
        0.45,
        1e-9,
    );
    // Default BasicContext audio hooks return 0.0 cleanly
    assert_eq!(eval_plus("audioLevel()"), Value::Number(0.0));
    assert_eq!(eval_plus("audio('bass')"), Value::Number(0.0));
}
