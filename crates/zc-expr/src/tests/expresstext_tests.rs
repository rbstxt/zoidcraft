use super::*;

#[test]
pub(crate) fn expresstext_config_parses_and_animates_full_keyframe_tracks() {
    use crate::expresstext::{
        EtPropReader, EtValue, EvalAux, LetterList, evaluate_stack, parse_express_text_config_str,
    };

    let json = r#"{
        "expressProperties": {
            "plainEnable": 1,
            "plainStrength": {
                "animated": true,
                "value": 0,
                "keyframes": [
                    { "frame": 0, "value": 0, "tween": 1 },
                    { "frame": 10, "value": 100, "tween": 1 },
                    { "frame": 20, "value": 50, "tween": 0 }
                ]
            },
            "plainPosition": {
                "objects": [
                    {
                        "animated": true,
                        "keyframes": [
                            { "frame": 0, "value": 0, "tween": 1 },
                            { "frame": 10, "value": 100, "tween": 2 }
                        ]
                    },
                    {
                        "animated": true,
                        "keyframes": [
                            { "frame": 0, "value": 0, "tween": 1, "controlPoints": [[-2, 0], [5, 0]] },
                            { "frame": 10, "value": 100, "tween": 257, "controlPoints": [[-5, 0], [2, 0]] }
                        ]
                    },
                    {
                        "value": 0,
                        "expression": "frame * 2"
                    }
                ]
            }
        }
    }"#;

    let cfg = parse_express_text_config_str(json).expect("animated config should parse");
    assert_eq!(cfg.effectors.len(), 1);
    let eff = &cfg.effectors[0];

    // Track metadata is preserved (all 3 keyframes, not truncated to first)
    let strength_track = eff.tracks.get("plainStrength").expect("strength track");
    assert!(strength_track.animated);
    assert_eq!(strength_track.keyframes.len(), 3);
    assert!(!eff.is_static("plainStrength"));
    assert!(!eff.is_static("plainPosition"));
    assert!(eff.is_static("plainEnable"));

    // Linear segment [0..10]: frame 5 => strength 50
    assert_near(
        eff.read("plainStrength", 5.0).unwrap().as_number(0.0),
        50.0,
        1e-9,
    );
    // Hold segment [10..20] (tween=0 on key at frame 20): frame 15 holds 100, frame 20 jumps to 50
    assert_near(
        eff.read("plainStrength", 15.0).unwrap().as_number(0.0),
        100.0,
        1e-9,
    );
    assert_near(
        eff.read("plainStrength", 20.0).unwrap().as_number(0.0),
        50.0,
        1e-9,
    );

    // Per-channel Vec3: X uses Quadratic EaseIn (tween=2 -> 0.5^2 * 100 = 25),
    // Y uses symmetric Bezier (tween=257 -> 50 at midpoint), Z uses expression `frame * 2` (= 10)
    let pos5 = eff.read("plainPosition", 5.0).unwrap();
    let EtValue::Vec3(p5) = pos5 else {
        panic!("expected Vec3, got {pos5:?}");
    };
    assert_near(p5[0], 25.0, 1e-9);
    assert_near(p5[1], 50.0, 1e-6);
    assert_near(p5[2], 10.0, 1e-9);

    // End-to-end effector stack evaluation animates across frames (does not freeze at frame 0!)
    let layers = [eff.as_layer()];
    let list = LetterList {
        total: 1,
        order: vec![0],
    };
    let aux = EvalAux::default();
    let c0 = evaluate_stack(&layers, 0.0, 0, &list, [0.0; 3], &aux);
    let c5 = evaluate_stack(&layers, 5.0, 0, &list, [0.0; 3], &aux);
    let c10 = evaluate_stack(&layers, 10.0, 0, &list, [0.0; 3], &aux);
    assert_near(c0.position[0], 0.0, 1e-9);
    // At frame 5: strength = 50% (0.5), plainPosition = [25, 50, 10] => [12.5, 25, 5]
    assert_near(c5.position[0], 12.5, 1e-9);
    assert_near(c5.position[1], 25.0, 1e-6);
    assert_near(c5.position[2], 5.0, 1e-9);
    // At frame 10: strength = 100% (1.0), plainPosition = [100, 100, 20] => [100, 100, 20]
    assert_near(c10.position[0], 100.0, 1e-9);
    assert_near(c10.position[1], 100.0, 1e-9);
    assert_near(c10.position[2], 20.0, 1e-9);
}
