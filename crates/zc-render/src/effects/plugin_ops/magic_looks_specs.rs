use super::*;

pub(crate) struct MagicLooksToolSpec {
    pub(crate) mode: u32,
    pub(crate) p0: [f32; 4],
    pub(crate) p1: [f32; 4],
    pub(crate) p2: [f32; 4],
    pub(crate) p3: [f32; 4],
    pub(crate) c0: [f32; 4],
    pub(crate) c1: [f32; 4],
    pub(crate) c2: [f32; 4],
    pub(crate) c3: [f32; 4],
    pub(crate) aux_json: Option<String>,
}

pub(crate) fn has_magic_looks_chain(params: &EffectParams) -> bool {
    if let Some(s) = params.string("looksInstances") {
        let trimmed = s.trim();
        if !trimmed.is_empty() && trimmed != "[]" && trimmed != "null" {
            return true;
        }
    }
    if let Some(s) = params.string("chainOrder")
        && !s.trim().is_empty()
    {
        return true;
    }
    params.values.keys().any(|k| {
        k.starts_with("ml_")
            || (k.ends_with("Enable")
                && match params.values.get(k) {
                    Some(EffectParamValue::Bool(true)) | Some(EffectParamValue::Int(1..)) => true,
                    Some(EffectParamValue::Float(f)) => *f > 0.5,
                    _ => false,
                })
    })
}

pub(crate) fn parse_hex_color(hex: &str) -> Option<[f32; 3]> {
    let s = hex.trim().trim_start_matches('#');
    if !s.is_ascii() {
        return None;
    }
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        return Some([
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        ]);
    }
    if s.len() == 3 {
        let r = u8::from_str_radix(&s[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&s[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&s[2..3], 16).ok()? * 17;
        return Some([
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        ]);
    }
    None
}

pub(crate) fn json_f32(
    obj: &serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
    default: f32,
) -> f32 {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(f) = v.as_f64() {
                return f as f32;
            }
            if let Some(b) = v.as_bool() {
                return if b { 1.0 } else { 0.0 };
            }
            if let Some(s) = v.as_str()
                && let Ok(f) = s.trim().parse::<f32>()
            {
                return f;
            }
        }
    }
    default
}

pub(crate) fn json_bool(
    obj: &serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
    default: bool,
) -> bool {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(b) = v.as_bool() {
                return b;
            }
            if let Some(f) = v.as_f64() {
                return f.abs() > 1e-6;
            }
        }
    }
    default
}

pub(crate) fn json_color(
    obj: &serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
    default: [f32; 3],
) -> [f32; 4] {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(s) = v.as_str() {
                if let Some(rgb) = parse_hex_color(s) {
                    return [rgb[0], rgb[1], rgb[2], 1.0];
                }
            } else if let Some(arr) = v.as_array() {
                if arr.len() >= 3 {
                    let mut rgb = [
                        arr[0].as_f64().unwrap_or(f64::from(default[0])) as f32,
                        arr[1].as_f64().unwrap_or(f64::from(default[1])) as f32,
                        arr[2].as_f64().unwrap_or(f64::from(default[2])) as f32,
                    ];
                    if rgb[0] > 1.5 || rgb[1] > 1.5 || rgb[2] > 1.5 {
                        rgb = [rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0];
                    }
                    return [rgb[0], rgb[1], rgb[2], 1.0];
                }
            } else if let Some(m) = v.as_object() {
                let mut rgb = [
                    m.get("r")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(f64::from(default[0])) as f32,
                    m.get("g")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(f64::from(default[1])) as f32,
                    m.get("b")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(f64::from(default[2])) as f32,
                ];
                if rgb[0] > 1.5 || rgb[1] > 1.5 || rgb[2] > 1.5 {
                    rgb = [rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0];
                }
                return [rgb[0], rgb[1], rgb[2], 1.0];
            }
        }
    }
    [default[0], default[1], default[2], 1.0]
}

pub(crate) fn json_string(
    obj: &serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
) -> Option<String> {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(s) = v.as_str() {
                return Some(s.to_owned());
            }
            if v.is_object() || v.is_array() {
                return Some(v.to_string());
            }
        }
    }
    None
}

pub(crate) fn canonical_magic_looks_tool_mode(raw: &str) -> Option<u32> {
    let norm = raw.trim().to_ascii_lowercase().replace('_', "-");
    match norm.as_str() {
        "color-contrast" | "colorcontrast" | "cc" => Some(0),
        "hsl-colors" | "hslcolors" | "hsl" => Some(1),
        "color-ranges" | "colorranges" => Some(2),
        "crush" => Some(3),
        "contrast" => Some(4),
        "color-reversal" | "colorreversal" => Some(5),
        "three-strip" | "threestrip" | "3-strip" => Some(6),
        "lift-gamma-gain" | "liftgammagain" | "lgg" => Some(7),
        "ranged-saturation" | "rangedsaturation" => Some(8),
        "warm-cool" | "warmcool" => Some(9),
        "four-way" | "fourway" | "4-way" | "4-way-color" => Some(10),
        "mojo" => Some(11),
        "auto-shoulder" | "autoshoulder" => Some(12),
        "curves" => Some(13),
        "s-curve" | "scurve" => Some(14),
        "lut" | "cube-lut" => Some(15),
        "lightflex" => Some(16),
        "deflare" => Some(17),
        "vignette" => Some(18),
        "haze-flare" | "hazeflare" => Some(19),
        "pop" => Some(20),
        "diffusion" => Some(21),
        "star-filter" | "starfilter" => Some(22),
        "anamorphic-flare" | "anamorphicflare" => Some(23),
        "lens-distortion" | "lensdistortion" => Some(24),
        "shutter-streak" | "shutterstreak" => Some(25),
        "edge-softness" | "edgesoftness" => Some(26),
        "chromatic-aberration" | "chromaticaberration" => Some(27),
        "telecine-net" | "telecinenet" => Some(28),
        _ => None,
    }
}

pub(crate) fn json_wheel_color(
    obj: &serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
    triples: &[(&str, &str, &str)],
    default: [f32; 3],
) -> [f32; 4] {
    for k in keys {
        if obj.contains_key(*k) {
            return json_color(obj, &[*k], default);
        }
    }
    for (rk, gk, bk) in triples {
        if obj.contains_key(*rk) || obj.contains_key(*gk) || obj.contains_key(*bk) {
            let mut rgb = [
                json_f32(obj, &[*rk], default[0]),
                json_f32(obj, &[*gk], default[1]),
                json_f32(obj, &[*bk], default[2]),
            ];
            if rgb[0] > 1.5 || rgb[1] > 1.5 || rgb[2] > 1.5 {
                rgb = [rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0];
            }
            return [rgb[0], rgb[1], rgb[2], 1.0];
        }
    }
    [default[0], default[1], default[2], 1.0]
}

pub(crate) fn build_magic_looks_tool_spec(
    mode: u32,
    cfg: &serde_json::Map<String, serde_json::Value>,
) -> MagicLooksToolSpec {
    let mut spec = MagicLooksToolSpec {
        mode,
        p0: [0.0; 4],
        p1: [0.0; 4],
        p2: [0.0; 4],
        p3: [0.0; 4],
        c0: [1.0, 1.0, 1.0, 1.0],
        c1: [1.0, 1.0, 1.0, 1.0],
        c2: [1.0, 1.0, 1.0, 1.0],
        c3: [1.0, 1.0, 1.0, 1.0],
        aux_json: None,
    };

    match mode {
        0 => {
            // color-contrast
            spec.p0 = [
                json_f32(cfg, &["ccPivot", "pivot"], 0.18),
                json_f32(cfg, &["ccExposure", "exposure"], 0.0),
                json_f32(cfg, &["ccContrast", "contrast"], 0.37),
                0.0,
            ];
            spec.c0 = json_color(cfg, &["ccColor", "color"], [1.0, 1.0, 1.0]);
        }
        1 => {
            // hsl-colors
            spec.p0 = [
                json_f32(cfg, &["hslRedSat", "hslSat0", "redSat"], 0.0),
                json_f32(cfg, &["hslOrangeSat", "hslSat1", "orangeSat"], 0.0),
                json_f32(cfg, &["hslYellowSat", "hslSat2", "yellowSat"], 0.0),
                json_f32(cfg, &["hslGreenSat", "hslSat3", "greenSat"], 0.0),
            ];
            spec.p1 = [
                json_f32(cfg, &["hslCyanSat", "hslSat4", "cyanSat"], 0.0),
                json_f32(cfg, &["hslBlueSat", "hslSat5", "blueSat"], 0.0),
                json_f32(cfg, &["hslPurpleSat", "hslSat6", "purpleSat"], 0.0),
                json_f32(cfg, &["hslMagentaSat", "hslSat7", "magentaSat"], 0.0),
            ];
            spec.p2 = [
                json_f32(cfg, &["hslRedLight", "hslLight0", "redLight"], 0.0),
                json_f32(cfg, &["hslOrangeLight", "hslLight1", "orangeLight"], 0.0),
                json_f32(cfg, &["hslYellowLight", "hslLight2", "yellowLight"], 0.0),
                json_f32(cfg, &["hslGreenLight", "hslLight3", "greenLight"], 0.0),
            ];
            spec.p3 = [
                json_f32(cfg, &["hslCyanLight", "hslLight4", "cyanLight"], 0.0),
                json_f32(cfg, &["hslBlueLight", "hslLight5", "blueLight"], 0.0),
                json_f32(cfg, &["hslPurpleLight", "hslLight6", "purpleLight"], 0.0),
                json_f32(cfg, &["hslMagentaLight", "hslLight7", "magentaLight"], 0.0),
            ];
        }
        2 => {
            // color-ranges
            spec.p0 = [
                json_f32(cfg, &["crStrength", "strength"], 1.0),
                json_f32(cfg, &["crHighlight", "highlight"], 0.75),
                json_f32(cfg, &["crMidtone", "midtone"], 0.5),
                json_f32(cfg, &["crShadow", "shadow"], 0.25),
            ];
            spec.p1 = [
                if json_bool(cfg, &["crShowThreshold", "showThreshold"], false) {
                    1.0
                } else {
                    0.0
                },
                0.0,
                0.0,
                0.0,
            ];
            spec.c0 = json_color(
                cfg,
                &["crHighlightColor", "highlightColor"],
                [1.0, 1.0, 1.0],
            );
            spec.c1 = json_color(cfg, &["crMidtoneColor", "midtoneColor"], [1.0, 1.0, 1.0]);
            spec.c2 = json_color(cfg, &["crShadowColor", "shadowColor"], [1.0, 1.0, 1.0]);
        }
        3 => {
            // crush
            spec.p0 = [
                json_f32(cfg, &["cruGamma", "crGamma", "gamma"], 1.2),
                json_f32(cfg, &["cruExposure", "crExposure", "exposure"], 0.0),
                0.0,
                0.0,
            ];
            spec.c0 = json_color(cfg, &["cruColor", "crColor", "color"], [1.0, 1.0, 1.0]);
        }
        4 => {
            // contrast
            spec.p0 = [
                json_f32(cfg, &["conContrast", "ctContrast", "contrast"], 0.25),
                json_f32(cfg, &["conPivot", "ctPivot", "pivot"], 0.18),
                json_f32(cfg, &["conExposure", "ctExposure", "exposure"], 0.0),
                0.0,
            ];
        }
        5 => {
            // color-reversal
            spec.p0 = [
                json_f32(cfg, &["crevStrength", "rvStrength", "strength"], 1.0),
                json_f32(cfg, &["crevExposure", "rvExposure", "exposure"], 0.0),
                0.0,
                0.0,
            ];
        }
        6 => {
            // three-strip
            spec.p0 = [
                json_f32(cfg, &["stripStrength", "tsStrength", "strength"], 1.0),
                json_f32(cfg, &["stripExposure", "tsExposure", "exposure"], 0.0),
                0.0,
                0.0,
            ];
        }
        7 => {
            // lift-gamma-gain
            spec.p0 = [
                json_f32(cfg, &["lggGammaSpace", "gammaSpace"], 2.2),
                json_f32(cfg, &["lggStrength", "strength"], 1.0),
                json_f32(cfg, &["lggExposure", "exposure"], 0.0),
                0.0,
            ];
            spec.c0 = json_wheel_color(
                cfg,
                &["lggLift", "lift"],
                &[
                    ("lggLiftR", "lggLiftG", "lggLiftB"),
                    ("liftR", "liftG", "liftB"),
                ],
                [1.0, 1.0, 1.0],
            );
            spec.c1 = json_wheel_color(
                cfg,
                &["lggGamma", "gamma"],
                &[
                    ("lggGammaR", "lggGammaG", "lggGammaB"),
                    ("gammaR", "gammaG", "gammaB"),
                ],
                [1.0, 1.0, 1.0],
            );
            spec.c2 = json_wheel_color(
                cfg,
                &["lggGain", "gain"],
                &[
                    ("lggGainR", "lggGainG", "lggGainB"),
                    ("gainR", "gainG", "gainB"),
                ],
                [1.0, 1.0, 1.0],
            );
        }
        8 => {
            // ranged-saturation
            spec.p0 = [
                json_f32(
                    cfg,
                    &["rsatSatHighlight", "rsSatHighlight", "satHighlight"],
                    1.0,
                ),
                json_f32(cfg, &["rsatSatMidtone", "rsSatMidtone", "satMidtone"], 1.0),
                json_f32(cfg, &["rsatSatShadow", "rsSatShadow", "satShadow"], 1.0),
                json_f32(cfg, &["rsatExposure", "rsExposure", "exposure"], 0.0),
            ];
            spec.p1 = [
                json_f32(
                    cfg,
                    &["rsatThHighlight", "rsThHighlight", "thHighlight"],
                    0.75,
                ),
                json_f32(cfg, &["rsatThMidtone", "rsThMidtone", "thMidtone"], 0.5),
                json_f32(cfg, &["rsatThShadow", "rsThShadow", "thShadow"], 0.25),
                if json_bool(
                    cfg,
                    &["rsatShowThreshold", "rsShowThreshold", "showThreshold"],
                    false,
                ) {
                    1.0
                } else {
                    0.0
                },
            ];
            spec.c0 = json_color(
                cfg,
                &["rsatBalance", "rsBalance", "balance"],
                [1.0, 1.0, 1.0],
            );
        }
        9 => {
            // warm-cool
            spec.p0 = [
                json_f32(cfg, &["wcWarmCool", "warmCool", "temperature"], 0.0),
                json_f32(cfg, &["wcTint", "tint"], 0.0),
                json_f32(cfg, &["wcExposure", "exposure"], 0.0),
                0.0,
            ];
        }
        10 => {
            // four-way
            spec.p0 = [
                json_f32(cfg, &["fw4Exposure", "fwExposure", "exposure"], 0.0),
                json_f32(cfg, &["fw4Contrast", "fwContrast", "contrast"], 0.0),
                json_f32(cfg, &["fw4Strength", "fwStrength", "strength"], 1.0),
                if json_bool(cfg, &["fw4Preview", "fwPreview", "preview"], false) {
                    1.0
                } else {
                    0.0
                },
            ];
            spec.c0 = json_wheel_color(
                cfg,
                &["fw4Shadows", "fwShadows", "shadows"],
                &[
                    ("fw4ShadowsR", "fw4ShadowsG", "fw4ShadowsB"),
                    ("fwShadowsR", "fwShadowsG", "fwShadowsB"),
                ],
                [1.0, 1.0, 1.0],
            );
            spec.c1 = json_wheel_color(
                cfg,
                &["fw4Midtones", "fwMidtones", "midtones"],
                &[
                    ("fw4MidtonesR", "fw4MidtonesG", "fw4MidtonesB"),
                    ("fwMidtonesR", "fwMidtonesG", "fwMidtonesB"),
                ],
                [1.0, 1.0, 1.0],
            );
            spec.c2 = json_wheel_color(
                cfg,
                &["fw4Highlights", "fwHighlights", "highlights"],
                &[
                    ("fw4HighlightsR", "fw4HighlightsG", "fw4HighlightsB"),
                    ("fwHighlightsR", "fwHighlightsG", "fwHighlightsB"),
                ],
                [1.0, 1.0, 1.0],
            );
            spec.c3 = json_wheel_color(
                cfg,
                &["fw4Global", "fwGlobal", "global"],
                &[
                    ("fw4GlobalR", "fw4GlobalG", "fw4GlobalB"),
                    ("fwGlobalR", "fwGlobalG", "fwGlobalB"),
                ],
                [1.0, 1.0, 1.0],
            );
        }
        11 => {
            // mojo
            spec.p0 = [
                json_f32(cfg, &["mojoMojo", "mjMojo", "mojo"], 0.5),
                json_f32(cfg, &["mojoPunch", "mjPunch", "punch"], 0.2),
                json_f32(cfg, &["mojoBleach", "mjBleach", "bleach"], 0.0),
                json_f32(cfg, &["mojoFade", "mjFade", "fade"], 0.0),
            ];
            spec.p1 = [
                json_f32(
                    cfg,
                    &["mojoBlueSqueeze", "mjBlueSqueeze", "blueSqueeze"],
                    0.0,
                ),
                json_f32(
                    cfg,
                    &["mojoSkinSqueeze", "mjSkinSqueeze", "skinSqueeze"],
                    0.0,
                ),
                json_f32(cfg, &["mojoExposure", "mjExposure", "exposure"], 0.0),
                json_f32(cfg, &["mojoCoolWarm", "mjCoolWarm", "coolWarm"], 0.0),
            ];
            spec.p2 = [
                json_f32(
                    cfg,
                    &["mojoGreenMagenta", "mjGreenMagenta", "greenMagenta"],
                    0.0,
                ),
                json_f32(
                    cfg,
                    &["mojoSkinYellowPink", "mjSkinYP", "skinYP", "skinYellowPink"],
                    0.0,
                ),
                json_f32(cfg, &["mojoStrength", "mjStrength", "strength"], 1.0),
                0.0,
            ];
        }
        12 => {
            // auto-shoulder
            spec.p0 = [
                json_f32(cfg, &["ashStrength", "asStrength", "strength"], 0.5),
                0.0,
                0.0,
                0.0,
            ];
        }
        13 => {
            // curves
            spec.aux_json = json_string(cfg, &["curvCurvesJson", "curvesJson", "curves"]);
            spec.p0 = [
                json_f32(cfg, &["curvShadowLift", "shadowLift"], 0.0),
                json_f32(cfg, &["curvMidGamma", "midGamma"], 1.0),
                json_f32(cfg, &["curvHighlightGain", "highlightGain"], 1.0),
                0.0,
            ];
        }
        14 => {
            // s-curve
            spec.aux_json = json_string(cfg, &["scvScurveJson", "scurveJson", "scurve", "points"]);
            spec.p0 = [
                json_f32(cfg, &["scvStrength", "strength"], 0.35),
                json_f32(cfg, &["scvPivot", "pivot"], 0.5),
                0.0,
                0.0,
            ];
        }
        15 => {
            // lut
            spec.p0 = [
                json_f32(cfg, &["lutMode", "mode"], 1.0),
                json_f32(cfg, &["lutStrength", "strength"], 1.0),
                json_f32(cfg, &["lutGamma", "gamma"], 0.0),
                0.0,
            ];
        }
        16 => {
            // lightflex
            spec.p0 = [
                json_f32(cfg, &["lflBoost", "lfBoost", "boost"], 1.0),
                json_f32(cfg, &["lflExposure", "lfExposure", "exposure"], 0.0),
                0.0,
                0.0,
            ];
            spec.c0 = json_color(cfg, &["lflColor", "lfColor", "color"], [1.0, 0.95, 0.85]);
        }
        17 => {
            // deflare
            spec.p0 = [
                json_f32(cfg, &["dflStrength", "dfStrength", "strength"], 0.5),
                json_f32(cfg, &["dflExposure", "dfExposure", "exposure"], 0.0),
                0.0,
                0.0,
            ];
        }
        18 => {
            // vignette
            spec.p0 = [
                json_f32(cfg, &["vigCenterX", "vgCenterX", "centerX"], 0.0),
                json_f32(cfg, &["vigCenterY", "vgCenterY", "centerY"], 0.0),
                json_f32(cfg, &["vigRadius", "vgRadius", "radius"], 0.75),
                json_f32(cfg, &["vigAspect", "vgAspect", "aspect"], 1.0),
            ];
            spec.p1 = [
                json_f32(cfg, &["vigSpread", "vgSpread", "spread"], 0.5),
                json_f32(cfg, &["vigFalloff", "vgFalloff", "falloff"], 0.5),
                json_f32(cfg, &["vigStrength", "vgStrength", "strength"], 0.5),
                json_f32(cfg, &["vigExposure", "vgExposure", "exposure"], 0.0),
            ];
            spec.c0 = json_color(cfg, &["vigColor", "vgColor", "color"], [1.0, 1.0, 1.0]);
        }
        19 => {
            // haze-flare
            spec.p0 = [
                json_f32(cfg, &["hazeSpillage", "hfSpillage", "spillage"], 0.35),
                json_f32(cfg, &["hazeSoftness", "hfSoftness", "softness"], 0.5),
                json_f32(cfg, &["hazeReach", "hfReach", "reach"], 0.5),
                json_f32(cfg, &["hazeExposure", "hfExposure", "exposure"], 0.0),
            ];
            spec.p1 = [
                json_f32(
                    cfg,
                    &["hazeReflectionExposure", "hfReflExposure", "reflExposure"],
                    0.0,
                ),
                json_f32(cfg, &["hazeReflection", "hfReflection", "reflection"], 0.0),
                json_f32(cfg, &["hazeMatteBoxSize", "hfMatteSize", "matteSize"], 0.9),
                json_f32(
                    cfg,
                    &["hazeMatteBoxShade", "hfMatteShade", "matteShade"],
                    0.0,
                ),
            ];
            spec.c0 = json_color(
                cfg,
                &["hazeTint", "hazeColor", "hfColor", "color"],
                [1.0, 0.92, 0.8],
            );
        }
        20 => {
            // pop
            spec.p0 = [
                json_f32(cfg, &["popPop", "pop", "strength"], 0.5),
                json_f32(cfg, &["popSize", "size"], 0.5),
                json_f32(cfg, &["popPreserveDetail", "preserveDetail"], 0.5),
                0.0,
            ];
        }
        21 => {
            // diffusion
            spec.p0 = [
                json_f32(cfg, &["difSize", "diffSize", "size"], 0.5),
                json_f32(cfg, &["difGrade", "diffGrade", "grade"], 1.0),
                json_f32(cfg, &["difGlow", "diffGlow", "glow"], 0.5),
                json_f32(
                    cfg,
                    &["difHighlightsOnly", "diffHighlightsOnly", "highlightsOnly"],
                    0.3,
                ),
            ];
            spec.p1 = [
                json_f32(
                    cfg,
                    &["difHighlightBias", "diffHighlightBias", "highlightBias"],
                    0.0,
                ),
                json_f32(cfg, &["difExposure", "diffExposure", "exposure"], 0.0),
                0.0,
                0.0,
            ];
            spec.c0 = json_color(cfg, &["difColor", "diffColor", "color"], [1.0, 1.0, 1.0]);
        }
        22 => {
            // star-filter
            spec.p0 = [
                json_f32(cfg, &["starSize", "sfSize", "size"], 0.5),
                json_f32(cfg, &["starBoost", "sfBoost", "boost"], 1.0),
                json_f32(cfg, &["starThreshold", "sfThreshold", "threshold"], 0.65),
                if json_bool(
                    cfg,
                    &["starShowThreshold", "sfShowThreshold", "showThreshold"],
                    false,
                ) {
                    1.0
                } else {
                    0.0
                },
            ];
            spec.p1 = [
                json_f32(cfg, &["starAngle", "sfAngle", "angle"], 45.0),
                0.0,
                0.0,
                0.0,
            ];
            spec.c0 = json_color(cfg, &["starColor", "sfColor", "color"], [1.0, 0.96, 0.85]);
        }
        23 => {
            // anamorphic-flare
            spec.p0 = [
                json_f32(cfg, &["anaSize", "afSize", "size"], 0.5),
                json_f32(cfg, &["anaBoost", "afBoost", "boost"], 1.0),
                json_f32(cfg, &["anaThreshold", "afThreshold", "threshold"], 0.65),
                if json_bool(
                    cfg,
                    &["anaShowThreshold", "afShowThreshold", "showThreshold"],
                    false,
                ) {
                    1.0
                } else {
                    0.0
                },
            ];
            spec.p1 = [
                json_f32(cfg, &["anaReflection", "afReflection", "reflection"], 0.0),
                json_f32(
                    cfg,
                    &["anaReflectionBoost", "afReflBoost", "reflBoost"],
                    0.5,
                ),
                0.0,
                0.0,
            ];
            spec.c0 = json_color(cfg, &["anaColor", "afColor", "color"], [0.4, 0.7, 1.0]);
        }
        24 => {
            // lens-distortion
            spec.p0 = [
                json_f32(cfg, &["lensDistortion", "ldDistortion", "distortion"], 0.1),
                json_f32(
                    cfg,
                    &["lensFlatten", "lensFlatness", "ldFlatness", "flatness"],
                    1.0,
                ),
                0.0,
                0.0,
            ];
        }
        25 => {
            // shutter-streak
            spec.p0 = [
                json_f32(cfg, &["shutSize", "ssSize", "size"], 0.5),
                json_f32(cfg, &["shutBoost", "ssBoost", "boost"], 0.5),
                json_f32(cfg, &["shutFalloff", "ssFalloff", "falloff"], 0.5),
                0.0,
            ];
        }
        26 => {
            // edge-softness
            spec.p0 = [
                json_f32(cfg, &["edgeBlurSize", "esBlurSize", "blurSize"], 0.02),
                json_f32(cfg, &["edgeQuality", "esQuality", "quality"], 2.0),
                json_f32(cfg, &["edgeCenterX", "esCenterX", "centerX"], 0.0),
                json_f32(cfg, &["edgeCenterY", "esCenterY", "centerY"], 0.0),
            ];
            spec.p1 = [
                json_f32(cfg, &["edgeRadius", "esRadius", "radius"], 0.5),
                json_f32(cfg, &["edgeAspect", "esAspect", "aspect"], 1.0),
                json_f32(cfg, &["edgeSpread", "esSpread", "spread"], 0.35),
                0.0,
            ];
        }
        27 => {
            // chromatic-aberration
            spec.p0 = [
                json_f32(cfg, &["caRedCyan", "redCyan"], 0.5),
                json_f32(cfg, &["caGreenMagenta", "greenMagenta"], 0.0),
                json_f32(cfg, &["caBlueYellow", "blueYellow"], 0.5),
                0.0,
            ];
        }
        28 => {
            // telecine-net
            spec.p0 = [
                json_f32(cfg, &["teleSize", "tnSize", "size"], 0.04),
                json_f32(cfg, &["teleStrength", "tnStrength", "strength"], 0.5),
                json_f32(cfg, &["teleExposure", "tnExposure", "exposure"], 0.0),
                0.0,
            ];
        }
        _ => {}
    }

    spec
}

pub(crate) fn magic_looks_flat_enable_keys(mode: u32) -> &'static [&'static str] {
    match mode {
        0 => &["ccEnable"],
        1 => &["hslEnable"],
        2 => &["crEnable"],
        3 => &["cruEnable"],
        4 => &["conEnable", "ctEnable"],
        5 => &["crevEnable", "rvEnable"],
        6 => &["stripEnable", "tsEnable"],
        7 => &["lggEnable"],
        8 => &["rsatEnable", "rsEnable"],
        9 => &["wcEnable"],
        10 => &["fw4Enable", "fwEnable"],
        11 => &["mojoEnable", "mjEnable"],
        12 => &["ashEnable", "asEnable"],
        13 => &["curvEnable"],
        14 => &["scvEnable"],
        15 => &["lutEnable"],
        16 => &["lflEnable", "lfEnable"],
        17 => &["dflEnable", "dfEnable"],
        18 => &["vigEnable", "vgEnable"],
        19 => &["hazeEnable", "hfEnable"],
        20 => &["popEnable"],
        21 => &["difEnable", "diffEnable"],
        22 => &["starEnable", "sfEnable"],
        23 => &["anaEnable", "afEnable"],
        24 => &["lensEnable", "ldEnable"],
        25 => &["shutEnable", "ssEnable"],
        26 => &["edgeEnable", "esEnable"],
        27 => &["caEnable"],
        28 => &["teleEnable", "tnEnable"],
        _ => &[],
    }
}

pub(crate) fn parse_magic_looks_chain(params: &EffectParams) -> Vec<MagicLooksToolSpec> {
    let mut out = Vec::new();

    // 1. Primary format: `looksInstances` JSON array of tool instance objects
    if let Some(json_str) = params.string("looksInstances")
        && let Ok(serde_json::Value::Array(items)) =
            serde_json::from_str::<serde_json::Value>(json_str)
    {
        for item in items {
            let Some(obj) = item.as_object() else {
                continue;
            };
            if !json_bool(obj, &["enabled", "on", "active"], true) {
                continue;
            }
            let tool_name = obj
                .get("toolId")
                .or_else(|| obj.get("tool"))
                .or_else(|| obj.get("type"))
                .or_else(|| obj.get("id"))
                .and_then(serde_json::Value::as_str);
            let Some(mode) = tool_name.and_then(canonical_magic_looks_tool_mode) else {
                continue;
            };
            // Merge top-level fields with nested `params` / `values` object if present
            let mut merged = obj.clone();
            if let Some(nested) = obj
                .get("params")
                .or_else(|| obj.get("values"))
                .and_then(serde_json::Value::as_object)
            {
                for (k, v) in nested {
                    merged.insert(k.clone(), v.clone());
                }
            }
            out.push(build_magic_looks_tool_spec(mode, &merged));
        }
        if !out.is_empty() {
            return out;
        }
    }

    // 2. Fallback: `chainOrder` (JSON array or comma-separated tool IDs) reading flat params
    if let Some(order_str) = params.string("chainOrder") {
        let names: Vec<String> =
            if let Ok(serde_json::Value::Array(arr)) = serde_json::from_str(order_str) {
                arr.into_iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            } else {
                order_str
                    .split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect()
            };
        let mut flat_map = serde_json::Map::new();
        for (k, v) in &params.values {
            let jv = match v {
                EffectParamValue::Float(f) => serde_json::json!(*f),
                EffectParamValue::Int(i) => serde_json::json!(*i),
                EffectParamValue::Bool(b) => serde_json::json!(*b),
                EffectParamValue::String(s) => serde_json::json!(s),
                EffectParamValue::Vec3(c) => serde_json::json!([c[0], c[1], c[2]]),
                EffectParamValue::Vec4(c) => serde_json::json!([c[0], c[1], c[2], c[3]]),
                _ => continue,
            };
            flat_map.insert(k.clone(), jv);
        }
        for name in names {
            if let Some(mode) = canonical_magic_looks_tool_mode(&name) {
                let en_keys = magic_looks_flat_enable_keys(mode);
                let explicitly_present = en_keys.iter().any(|k| flat_map.contains_key(*k));
                if explicitly_present && !json_bool(&flat_map, en_keys, true) {
                    continue;
                }
                out.push(build_magic_looks_tool_spec(mode, &flat_map));
            }
        }
    } else {
        // 3. Fallback: Zoidium flat-param `<pfx>Enable` flags without explicit `chainOrder`
        let mut flat_map = serde_json::Map::new();
        for (k, v) in &params.values {
            let jv = match v {
                EffectParamValue::Float(f) => serde_json::json!(*f),
                EffectParamValue::Int(i) => serde_json::json!(*i),
                EffectParamValue::Bool(b) => serde_json::json!(*b),
                EffectParamValue::String(s) => serde_json::json!(s),
                EffectParamValue::Vec3(c) => serde_json::json!([c[0], c[1], c[2]]),
                EffectParamValue::Vec4(c) => serde_json::json!([c[0], c[1], c[2], c[3]]),
                _ => continue,
            };
            flat_map.insert(k.clone(), jv);
        }
        for mode in 0..=28u32 {
            let en_keys = magic_looks_flat_enable_keys(mode);
            if en_keys.iter().any(|k| flat_map.contains_key(*k))
                && json_bool(&flat_map, en_keys, false)
            {
                out.push(build_magic_looks_tool_spec(mode, &flat_map));
            }
        }
    }

    out
}
