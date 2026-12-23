use super::*;

pub(super) fn default_zoidium_params(id: &str) -> Option<BTreeMap<String, PropertyTrack>> {
    let mut p = BTreeMap::new();
    match id {
        "echo" => {
            p.insert("echoes".into(), PropertyTrack::number(3.0));
            p.insert("delay".into(), PropertyTrack::number(2.0));
            p.insert("opacity".into(), PropertyTrack::number(0.7));
            p.insert("decay".into(), PropertyTrack::number(0.65));
            p.insert("composite".into(), PropertyTrack::option(2));
        }
        "timeoffset" => {
            p.insert("offset".into(), PropertyTrack::number(0.0));
            p.insert("units".into(), PropertyTrack::option(0));
        }
        "posterizetime" => {
            p.insert("fps".into(), PropertyTrack::number(12.0));
        }
        "timeremap" => {
            p.insert("remap".into(), PropertyTrack::option(1));
            p.insert("mode".into(), PropertyTrack::option(0));
            p.insert("sourceTime".into(), PropertyTrack::number(0.0));
            p.insert("speed".into(), PropertyTrack::number(1.0));
            p.insert("blend".into(), PropertyTrack::option(0));
        }
        "timedisplacement" => {
            p.insert("source".into(), PropertyTrack::list(""));
            p.insert("sourceImage".into(), PropertyTrack::asset(None));
            p.insert("maxTime".into(), PropertyTrack::number(1.0));
            p.insert("resolution".into(), PropertyTrack::number(16.0));
            p.insert("stretchMap".into(), PropertyTrack::option(1));
        }
        "ccwidetime" => {
            p.insert("forwardSteps".into(), PropertyTrack::number(3.0));
            p.insert("backwardSteps".into(), PropertyTrack::number(3.0));
            p.insert("nativeMotionBlur".into(), PropertyTrack::option(0));
        }
        "timedifference" => {
            p.insert("offset".into(), PropertyTrack::number(1.0));
            p.insert("contrast".into(), PropertyTrack::number(0.0));
            p.insert("absoluteDifference".into(), PropertyTrack::option(1));
            p.insert("alphaChannel".into(), PropertyTrack::option(0));
        }
        "colorcurves" => {
            p.insert(
                "curves".into(),
                PropertyTrack::constant(PropertyValue::Curve(serde_json::json!({
                    "rgb": [[0.0, 0.0], [1.0, 1.0]],
                    "r": [[0.0, 0.0], [1.0, 1.0]],
                    "g": [[0.0, 0.0], [1.0, 1.0]],
                    "b": [[0.0, 0.0], [1.0, 1.0]],
                    "a": [[0.0, 0.0], [1.0, 1.0]]
                }))),
            );
            p.insert("affectAlpha".into(), PropertyTrack::option(0));
        }
        "radialblurspin" => {
            p.insert("density".into(), PropertyTrack::number(0.5));
            p.insert("dither".into(), PropertyTrack::number(0.5));
            p.insert("decay".into(), PropertyTrack::number(0.9));
            p.insert("center".into(), PropertyTrack::vec2([0.5, 0.5]));
            p.insert("overbright".into(), PropertyTrack::option(0));
            p.insert("weight".into(), PropertyTrack::number(0.2));
        }
        "dropshadow" => {
            p.insert("color".into(), PropertyTrack::color([0.0, 0.0, 0.0]));
            p.insert("opacity".into(), PropertyTrack::number(0.5));
            p.insert("angle".into(), PropertyTrack::number(135.0));
            p.insert("distance".into(), PropertyTrack::number(10.0));
            p.insert("blur".into(), PropertyTrack::number(10.0));
            p.insert("shadowOnly".into(), PropertyTrack::option(0));
        }
        "radialshadow" => {
            p.insert("color".into(), PropertyTrack::color([0.0, 0.0, 0.0]));
            p.insert("opacity".into(), PropertyTrack::number(50.0));
            p.insert("lightSource".into(), PropertyTrack::vec2([0.3, 0.2]));
            p.insert("projectionDistance".into(), PropertyTrack::number(10.0));
            p.insert("softness".into(), PropertyTrack::number(0.0));
            p.insert("render".into(), PropertyTrack::option(0));
            p.insert("colorInfluence".into(), PropertyTrack::number(0.0));
            p.insert("shadowOnly".into(), PropertyTrack::option(0));
        }
        "colordiffkey" => {
            p.insert("view".into(), PropertyTrack::option(0));
            p.insert("keyColor".into(), PropertyTrack::color([0.0, 1.0, 0.0]));
            p.insert("colorMatchingAccuracy".into(), PropertyTrack::option(0));
            p.insert("partialAInBlack".into(), PropertyTrack::number(0.0));
            p.insert("partialAInWhite".into(), PropertyTrack::number(255.0));
            p.insert("partialAGamma".into(), PropertyTrack::number(1.0));
            p.insert("partialAOutBlack".into(), PropertyTrack::number(0.0));
            p.insert("partialAOutWhite".into(), PropertyTrack::number(255.0));
            p.insert("partialBInBlack".into(), PropertyTrack::number(0.0));
            p.insert("partialBInWhite".into(), PropertyTrack::number(255.0));
            p.insert("partialBGamma".into(), PropertyTrack::number(1.0));
            p.insert("partialBOutBlack".into(), PropertyTrack::number(0.0));
            p.insert("partialBOutWhite".into(), PropertyTrack::number(255.0));
            p.insert("blackLevel".into(), PropertyTrack::number(0.0));
            p.insert("whiteLevel".into(), PropertyTrack::number(255.0));
            p.insert("gamma".into(), PropertyTrack::number(1.0));
        }
        "advspill" => {
            p.insert("method".into(), PropertyTrack::option(0));
            p.insert("keyColor".into(), PropertyTrack::color([0.0, 1.0, 0.0]));
            p.insert("suppression".into(), PropertyTrack::number(100.0));
            p.insert("tolerance".into(), PropertyTrack::number(50.0));
            p.insert("desaturate".into(), PropertyTrack::number(0.0));
            p.insert("spillRange".into(), PropertyTrack::number(50.0));
            p.insert("spillColorCorrection".into(), PropertyTrack::number(0.0));
            p.insert("lumaCorrection".into(), PropertyTrack::number(0.0));
        }
        "keycleaner" => {
            p.insert("additionalEdgeRadius".into(), PropertyTrack::number(3.0));
            p.insert("reduceChatter".into(), PropertyTrack::option(0));
            p.insert("alphaContrast".into(), PropertyTrack::number(100.0));
            p.insert("strength".into(), PropertyTrack::number(100.0));
        }
        "linearcolorkey" => {
            p.insert("view".into(), PropertyTrack::option(0));
            p.insert("keyColor".into(), PropertyTrack::color([0.0, 0.0, 1.0]));
            p.insert("matchColors".into(), PropertyTrack::option(0));
            p.insert("tolerance".into(), PropertyTrack::number(10.0));
            p.insert("softness".into(), PropertyTrack::number(10.0));
            p.insert("keyOperation".into(), PropertyTrack::option(0));
        }
        "radiowaves" => {
            p.insert("producerPoint".into(), PropertyTrack::vec2([0.5, 0.5]));
            p.insert("frequency".into(), PropertyTrack::number(1.0));
            p.insert("expansion".into(), PropertyTrack::number(100.0));
            p.insert("orientation".into(), PropertyTrack::number(0.0));
            p.insert("direction".into(), PropertyTrack::number(90.0));
            p.insert("velocity".into(), PropertyTrack::number(0.0));
            p.insert("spin".into(), PropertyTrack::number(0.0));
            p.insert("lifespan".into(), PropertyTrack::number(2.0));
            p.insert("reflection".into(), PropertyTrack::option(0));
            p.insert("waveType".into(), PropertyTrack::option(0));
            p.insert("sides".into(), PropertyTrack::number(64.0));
            p.insert("star".into(), PropertyTrack::option(0));
            p.insert("starDepth".into(), PropertyTrack::number(-0.3));
            p.insert("profile".into(), PropertyTrack::option(0));
            p.insert("color".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("opacity".into(), PropertyTrack::number(100.0));
            p.insert("fadeIn".into(), PropertyTrack::number(0.0));
            p.insert("fadeOut".into(), PropertyTrack::number(0.0));
            p.insert("startWidth".into(), PropertyTrack::number(5.0));
            p.insert("endWidth".into(), PropertyTrack::number(5.0));
            p.insert("composite".into(), PropertyTrack::option(1));
        }
        "beam" => {
            p.insert("startPoint".into(), PropertyTrack::vec2([0.25, 0.5]));
            p.insert("endPoint".into(), PropertyTrack::vec2([0.75, 0.5]));
            p.insert("length".into(), PropertyTrack::number(25.0));
            p.insert("time".into(), PropertyTrack::number_with_expr(0.5, "time"));
            p.insert("startThickness".into(), PropertyTrack::number(8.0));
            p.insert("endThickness".into(), PropertyTrack::number(8.0));
            p.insert("softness".into(), PropertyTrack::number(20.0));
            p.insert("insideColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("outsideColor".into(), PropertyTrack::color([0.4, 0.4, 1.0]));
            p.insert("perspective".into(), PropertyTrack::option(1));
            p.insert("composite".into(), PropertyTrack::option(1));
        }
        "numbers" => {
            p.insert("format".into(), PropertyTrack::option(0));
            p.insert("randomValues".into(), PropertyTrack::option(0));
            p.insert("seed".into(), PropertyTrack::number(1.0));
            p.insert("value".into(), PropertyTrack::number(0.0));
            p.insert("decimalPlaces".into(), PropertyTrack::number(2.0));
            p.insert("currentTime".into(), PropertyTrack::option(0));
            p.insert("position".into(), PropertyTrack::vec2([0.5, 0.5]));
            p.insert("displayOptions".into(), PropertyTrack::option(0));
            p.insert("fillColor".into(), PropertyTrack::color([1.0, 0.0, 0.0]));
            p.insert("strokeColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("strokeWidth".into(), PropertyTrack::number(2.0));
            p.insert("size".into(), PropertyTrack::number(36.0));
            p.insert("tracking".into(), PropertyTrack::number(0.0));
            p.insert("proportionalSpacing".into(), PropertyTrack::option(1));
            p.insert("compositeOnOriginal".into(), PropertyTrack::option(1));
        }
        "timecode" => {
            p.insert("displayFormat".into(), PropertyTrack::option(0));
            p.insert("timeSource".into(), PropertyTrack::option(0));
            p.insert("timeUnits".into(), PropertyTrack::number(30.0));
            p.insert("dropFrame".into(), PropertyTrack::option(0));
            p.insert("startingFrame".into(), PropertyTrack::number(0.0));
            p.insert("textPosition".into(), PropertyTrack::vec2([0.5, 0.9]));
            p.insert("textSize".into(), PropertyTrack::number(36.0));
            p.insert("textColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("showBox".into(), PropertyTrack::option(1));
            p.insert("boxColor".into(), PropertyTrack::color([0.0, 0.0, 0.0]));
            p.insert("opacity".into(), PropertyTrack::number(100.0));
            p.insert("renderOnOriginal".into(), PropertyTrack::option(1));
        }
        "ccpageturn" => {
            p.insert("foldPosition".into(), PropertyTrack::vec2([0.7, 0.7]));
            p.insert("foldDirection".into(), PropertyTrack::number(315.0));
            p.insert("foldRadius".into(), PropertyTrack::number(20.0));
            p.insert("lightDirection".into(), PropertyTrack::number(-45.0));
            p.insert("render".into(), PropertyTrack::option(0));
            p.insert("backSource".into(), PropertyTrack::option(0));
            p.insert("backPageOpacity".into(), PropertyTrack::number(75.0));
            p.insert("paperColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
        }
        "cardwipe" => {
            p.insert("completion".into(), PropertyTrack::number(0.0));
            p.insert("transitionWidth".into(), PropertyTrack::number(50.0));
            p.insert("rows".into(), PropertyTrack::number(8.0));
            p.insert("columns".into(), PropertyTrack::number(8.0));
            p.insert("cardScale".into(), PropertyTrack::number(1.0));
            p.insert("flipAxis".into(), PropertyTrack::option(0));
            p.insert("flipDirection".into(), PropertyTrack::option(0));
            p.insert("flipOrder".into(), PropertyTrack::option(0));
            p.insert("timingRandomness".into(), PropertyTrack::number(0.0));
            p.insert("randomSeed".into(), PropertyTrack::number(1.0));
            p.insert("backLayer".into(), PropertyTrack::option(1));
            p.insert("backColor".into(), PropertyTrack::color([0.0, 0.0, 0.0]));
            p.insert("cameraDistance".into(), PropertyTrack::number(2.0));
            p.insert("lightIntensity".into(), PropertyTrack::number(1.0));
            p.insert("ambientLight".into(), PropertyTrack::number(0.25));
        }
        "ccpixelpolly" => {
            p.insert("force".into(), PropertyTrack::number(100.0));
            p.insert("gravity".into(), PropertyTrack::number(1.0));
            p.insert("spinning".into(), PropertyTrack::number(0.0));
            p.insert("forceCenter".into(), PropertyTrack::vec2([0.5, 0.5]));
            p.insert("directionRandomness".into(), PropertyTrack::number(10.0));
            p.insert("speedRandomness".into(), PropertyTrack::number(10.0));
            p.insert("gridSpacing".into(), PropertyTrack::number(10.0));
            p.insert("object".into(), PropertyTrack::option(0));
            p.insert("enableDepthSort".into(), PropertyTrack::option(1));
            p.insert("startTime".into(), PropertyTrack::number(0.0));
            p.insert("randomSeed".into(), PropertyTrack::number(1.0));
        }
        "layerinput" => {
            p.insert("source".into(), PropertyTrack::list(""));
            p.insert("sourceImage".into(), PropertyTrack::asset(None));
            p.insert("opacity".into(), PropertyTrack::number(1.0));
        }
        "layerinputdisplacement" => {
            p.insert("source".into(), PropertyTrack::list(""));
            p.insert("sourceImage".into(), PropertyTrack::asset(None));
            p.insert("displacementOffset".into(), PropertyTrack::vec2([0.0, 0.0]));
            p.insert("uDisplacement".into(), PropertyTrack::vec3([1.0, 0.0, 0.0]));
            p.insert("vDisplacement".into(), PropertyTrack::vec3([1.0, 0.0, 0.0]));
            p.insert("amount".into(), PropertyTrack::number(0.1));
            p.insert("offset".into(), PropertyTrack::vec2([0.0, 0.0]));
            p.insert("scale".into(), PropertyTrack::vec2([1.0, 1.0]));
            p.insert("rotation".into(), PropertyTrack::number(0.0));
            p.insert("wrap".into(), PropertyTrack::option(2));
        }
        "nodeeffect" => {
            p.insert(
                "graph".into(),
                PropertyTrack::constant(PropertyValue::Json(serde_json::json!({
                    "schemaVersion": 1,
                    "nodes": [
                        {
                            "id": "n1",
                            "type": "layer",
                            "title": "Source Layer",
                            "x": 40.0,
                            "y": 120.0,
                            "params": {}
                        },
                        {
                            "id": "n2",
                            "type": "output",
                            "title": "Effect Output",
                            "x": 360.0,
                            "y": 120.0,
                            "params": {}
                        }
                    ],
                    "links": [
                        {
                            "from": "n1",
                            "fromPort": "color",
                            "to": "n2",
                            "toPort": "color"
                        },
                        {
                            "from": "n1",
                            "fromPort": "alpha",
                            "to": "n2",
                            "toPort": "alpha"
                        }
                    ]
                }))),
            );
        }
        "magiclooks" => {
            p.insert("strength".into(), PropertyTrack::number(1.0));
            p.insert("exposure".into(), PropertyTrack::number(0.0));
            p.insert("contrast".into(), PropertyTrack::number(1.0));
            p.insert("saturation".into(), PropertyTrack::number(1.0));
            p.insert("diffusion".into(), PropertyTrack::number(0.0));
            p.insert("temperature".into(), PropertyTrack::number(0.0));
            p.insert("tint".into(), PropertyTrack::number(0.0));
            p.insert("splitBalance".into(), PropertyTrack::number(0.5));
            p.insert("vignetteStrength".into(), PropertyTrack::number(0.0));
            p.insert("vignetteRadius".into(), PropertyTrack::number(0.75));
            p.insert("chromaticAberration".into(), PropertyTrack::number(0.0));
            p.insert("grain".into(), PropertyTrack::number(0.0));
            p.insert("shadowTint".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert(
                "highlightTint".into(),
                PropertyTrack::color([1.0, 1.0, 1.0]),
            );
            p.insert(
                "looksInstances".into(),
                PropertyTrack::constant(PropertyValue::Json(serde_json::json!([]))),
            );
        }
        "vhs" => {
            p.insert("timeMode".into(), PropertyTrack::number(1.0));
            p.insert("time".into(), PropertyTrack::number(0.0));
            p.insert("amount".into(), PropertyTrack::number(1.0));
            p.insert("signalStrength".into(), PropertyTrack::number(0.25));
            p.insert("colorStripes".into(), PropertyTrack::number(0.25));
            p.insert("chromaCrawl".into(), PropertyTrack::number(0.2));
            p.insert("chromaLoss".into(), PropertyTrack::number(0.05));
            p.insert("flicker".into(), PropertyTrack::number(0.08));
            p.insert("vhsSharpen".into(), PropertyTrack::number(0.35));
            p.insert("interlace".into(), PropertyTrack::number(0.4));
            p.insert("staticWarp".into(), PropertyTrack::number(0.2));
            p.insert("fastForward".into(), PropertyTrack::number(0.0));
            p.insert("tracking".into(), PropertyTrack::number(0.25));
            p.insert("anisotropyWarp".into(), PropertyTrack::number(0.0));
            p.insert("rgbSplit".into(), PropertyTrack::number(0.12));
            p.insert("tear".into(), PropertyTrack::number(0.12));
            p.insert("humBar".into(), PropertyTrack::number(0.1));
            p.insert("blueScreen".into(), PropertyTrack::number(0.0));
            p.insert("skew".into(), PropertyTrack::number(0.25));
            p.insert("crease".into(), PropertyTrack::number(0.0));
            p.insert("ghost".into(), PropertyTrack::number(0.08));
            p.insert("osd".into(), PropertyTrack::number(0.0));
            p.insert("noiseEvo".into(), PropertyTrack::number(0.5));
            p.insert("noiseOpacity".into(), PropertyTrack::number(0.4));
            p.insert("blinds".into(), PropertyTrack::number(0.0));
            p.insert("snowDots".into(), PropertyTrack::number(0.0));
            p.insert("speedDots".into(), PropertyTrack::number(0.0));
            p.insert("anisoSnow".into(), PropertyTrack::number(0.0));
            p.insert("jitterX".into(), PropertyTrack::number(0.3));
            p.insert("jitterY".into(), PropertyTrack::number(0.3));
            p.insert("roll".into(), PropertyTrack::number(0.0));
            p.insert("rollSpeed".into(), PropertyTrack::number(1.5));
            p.insert("persistence".into(), PropertyTrack::number(0.25));
            p.insert("glitchSeed".into(), PropertyTrack::number(0.0));
        }
        "jpegdamage" => {
            p.insert("timeMode".into(), PropertyTrack::number(1.0));
            p.insert("time".into(), PropertyTrack::number(0.0));
            p.insert("amount".into(), PropertyTrack::number(1.0));
            p.insert("quality".into(), PropertyTrack::number(0.1));
            p.insert("resFactor".into(), PropertyTrack::number(1.0));
            p.insert("resRelX".into(), PropertyTrack::number(1.0));
            p.insert("allFreq".into(), PropertyTrack::number(1.0));
            p.insert("xFreq".into(), PropertyTrack::number(1.0));
            p.insert("yFreq".into(), PropertyTrack::number(1.0));
            p.insert("lowFreq".into(), PropertyTrack::number(1.0));
            p.insert("midFreq".into(), PropertyTrack::number(1.0));
            p.insert("highFreq".into(), PropertyTrack::number(1.0));
            p.insert("affectLuma".into(), PropertyTrack::number(1.0));
            p.insert("affectChroma".into(), PropertyTrack::number(0.5));
            p.insert("errRate".into(), PropertyTrack::number(0.0));
            p.insert("errDensity".into(), PropertyTrack::number(0.75));
            p.insert("errAmp".into(), PropertyTrack::number(1.0));
            p.insert("errCoherence".into(), PropertyTrack::number(1.0));
            p.insert("jitterFrames".into(), PropertyTrack::number(1.0));
            p.insert("randSeed".into(), PropertyTrack::number(0.123));
            p.insert("scaleLights".into(), PropertyTrack::number(1.0));
            p.insert("offsetDarks".into(), PropertyTrack::number(0.0));
            p.insert("saturation".into(), PropertyTrack::number(1.0));
        }
        "datamosh" => {
            p.insert("algorithm".into(), PropertyTrack::option(12));
            p.insert("hold".into(), PropertyTrack::number(0.15));
            p.insert("speed".into(), PropertyTrack::number(1.0));
            p.insert("timeMode".into(), PropertyTrack::number(1.0));
            p.insert("time".into(), PropertyTrack::number(0.0));
            p.insert("amount".into(), PropertyTrack::number(1.0));
            p.insert("interval".into(), PropertyTrack::number(30.0));
            p.insert("samples".into(), PropertyTrack::number(4.0));
            p.insert("motion".into(), PropertyTrack::option(0));
            p.insert("intensity".into(), PropertyTrack::number(0.6));
            p.insert("acceleration".into(), PropertyTrack::number(0.35));
            p.insert("blend".into(), PropertyTrack::number(0.8));
            p.insert("threshold".into(), PropertyTrack::number(0.12));
            p.insert("blockSize".into(), PropertyTrack::number(12.0));
            p.insert("seed".into(), PropertyTrack::number(0.0));
        }
        "tracery" => {
            p.insert("detectEnable".into(), PropertyTrack::option(1));
            p.insert("keyColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("threshold".into(), PropertyTrack::number(50.0));
            p.insert("showMask".into(), PropertyTrack::option(0));
            p.insert("blurStrength".into(), PropertyTrack::number(5.0));
            p.insert("alphaLayer".into(), PropertyTrack::option(0));
            p.insert("detectionQuality".into(), PropertyTrack::option(2));
            p.insert("boxEnable".into(), PropertyTrack::option(1));
            p.insert("boxShape".into(), PropertyTrack::option(0));
            p.insert("boxColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("boxOpacity".into(), PropertyTrack::number(1.0));
            p.insert("boxLineWidth".into(), PropertyTrack::number(2.0));
            p.insert("boxFill".into(), PropertyTrack::option(0));
            p.insert("boxFillColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("boxFillOpacity".into(), PropertyTrack::number(0.25));
            p.insert("markerShape".into(), PropertyTrack::option(0));
            p.insert("markerSize".into(), PropertyTrack::number(14.0));
            p.insert(
                "markerColor".into(),
                PropertyTrack::color([1.0, 0.15, 0.15]),
            );
            p.insert("markerOpacity".into(), PropertyTrack::number(1.0));
            p.insert("markerRotation".into(), PropertyTrack::number(0.0));
            p.insert("markerSides".into(), PropertyTrack::number(5.0));
            p.insert("markerFilled".into(), PropertyTrack::option(1));
            p.insert("gridEnable".into(), PropertyTrack::option(0));
            p.insert("gridMode".into(), PropertyTrack::option(0));
            p.insert("gridDivisions".into(), PropertyTrack::number(8.0));
            p.insert("gridColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("gridOpacity".into(), PropertyTrack::number(0.25));
            p.insert("linesEnable".into(), PropertyTrack::option(1));
            p.insert("lineType".into(), PropertyTrack::option(0));
            p.insert("lineColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("lineOpacity".into(), PropertyTrack::number(1.0));
            p.insert("lineThickness".into(), PropertyTrack::number(3.6));
            p.insert("splineTension".into(), PropertyTrack::number(0.0));
            p.insert("splineContinuity".into(), PropertyTrack::number(0.0));
            p.insert("splineBias".into(), PropertyTrack::number(0.0));
            p.insert("showHandles".into(), PropertyTrack::option(0));
            p.insert("lineCorner".into(), PropertyTrack::number(0.5));
            p.insert("dashEnable".into(), PropertyTrack::option(0));
            p.insert("dashLength".into(), PropertyTrack::number(10.0));
            p.insert("dashGap".into(), PropertyTrack::number(5.0));
            p.insert("arrowEnable".into(), PropertyTrack::option(0));
            p.insert("arrowColor".into(), PropertyTrack::color([0.6, 0.6, 1.0]));
            p.insert("arrowOpacity".into(), PropertyTrack::number(1.0));
            p.insert("arrowSize".into(), PropertyTrack::number(23.0));
            p.insert("arrowAngle".into(), PropertyTrack::number(0.4));
            p.insert("arrowPosition".into(), PropertyTrack::number(0.7));
            p.insert("arrowFilled".into(), PropertyTrack::option(1));
            p.insert("labelsEnable".into(), PropertyTrack::option(1));
            p.insert("labelMode".into(), PropertyTrack::option(0));
            p.insert("labelFontSize".into(), PropertyTrack::number(20.0));
            p.insert("labelColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("labelOpacity".into(), PropertyTrack::number(1.0));
            for n in 1..=6 {
                p.insert(
                    format!("point{n}Enable"),
                    PropertyTrack::option(if n == 1 { 1 } else { 0 }),
                );
                p.insert(format!("point{n}X"), PropertyTrack::number(50.0));
                p.insert(format!("point{n}Y"), PropertyTrack::number(50.0));
                p.insert(format!("point{n}Size"), PropertyTrack::number(120.0));
                p.insert(
                    format!("point{n}Label"),
                    PropertyTrack::text(format!("P{n}")),
                );
                p.insert(format!("point{n}LabelDX"), PropertyTrack::number(150.0));
                p.insert(format!("point{n}LabelDY"), PropertyTrack::number(-70.0));
            }
        }
        "ascii" => {
            p.insert(
                "backgroundColor".into(),
                PropertyTrack::color([0.03, 0.03, 0.04]),
            );
            p.insert("blockSize".into(), PropertyTrack::number(23.0));
            p.insert("contrast".into(), PropertyTrack::number(1.0));
            p.insert("brightness".into(), PropertyTrack::number(0.0));
            p.insert("fontFamily".into(), PropertyTrack::option(0));
            p.insert("charSize".into(), PropertyTrack::number(18.0));
            p.insert("charset".into(), PropertyTrack::option(0));
            p.insert("customChars".into(), PropertyTrack::text("@%#*+=-:. "));
            p.insert("blackFill".into(), PropertyTrack::text("@"));
            p.insert("blackStroke".into(), PropertyTrack::text(""));
            p.insert("blackColor".into(), PropertyTrack::color([1.0, 0.16, 0.16]));
            p.insert("blackOpacity".into(), PropertyTrack::number(1.0));
            p.insert("whiteFill".into(), PropertyTrack::text("#"));
            p.insert("whiteStroke".into(), PropertyTrack::text(""));
            p.insert("whiteColor".into(), PropertyTrack::color([1.0, 0.35, 0.35]));
            p.insert("whiteOpacity".into(), PropertyTrack::number(1.0));
            p.insert("greyFill".into(), PropertyTrack::text("+"));
            p.insert("greyStroke".into(), PropertyTrack::text(""));
            p.insert("greyColor".into(), PropertyTrack::color([0.75, 0.2, 0.2]));
            p.insert("greyOpacity".into(), PropertyTrack::number(1.0));
            p.insert("alphaFill".into(), PropertyTrack::text(" "));
            p.insert("alphaStroke".into(), PropertyTrack::text(""));
            p.insert("alphaColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("alphaOpacity".into(), PropertyTrack::number(1.0));
            p.insert("colorMode".into(), PropertyTrack::option(0));
            p.insert(
                "duotoneDark".into(),
                PropertyTrack::color([0.05, 0.05, 0.08]),
            );
            p.insert("duotoneLight".into(), PropertyTrack::color([1.0, 0.2, 0.3]));
            p.insert("monoColor".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("randomCharacters".into(), PropertyTrack::option(0));
            p.insert("randomScale".into(), PropertyTrack::number(0.0));
            p.insert("noiseIntensity".into(), PropertyTrack::number(0.0));
            p.insert("sineEnable".into(), PropertyTrack::option(0));
            p.insert("sineRadial".into(), PropertyTrack::option(0));
            p.insert("sineSpeed".into(), PropertyTrack::number(1.0));
            p.insert("sineFrequency".into(), PropertyTrack::number(1.0));
            p.insert("sineSize".into(), PropertyTrack::number(50.0));
            p.insert("sineIntensity".into(), PropertyTrack::number(50.0));
            p.insert("noiseEnable".into(), PropertyTrack::option(0));
            p.insert("noiseType".into(), PropertyTrack::option(0));
            p.insert("noiseScale".into(), PropertyTrack::number(1.0));
            p.insert("noiseSpeed".into(), PropertyTrack::number(1.0));
            p.insert("noiseOctaves".into(), PropertyTrack::number(3.0));
            p.insert("noisePersistence".into(), PropertyTrack::number(0.9));
            p.insert("scrollEnable".into(), PropertyTrack::option(0));
            p.insert("scrollWaves".into(), PropertyTrack::number(1.0));
            p.insert("scrollSpeed".into(), PropertyTrack::number(3.0));
            p.insert("glitchEnable".into(), PropertyTrack::option(0));
            p.insert("glitchAmount".into(), PropertyTrack::number(60.0));
            p.insert("glitchSpeed".into(), PropertyTrack::number(3.0));
        }
        "echo-legacy" => {
            p.insert("mode".into(), PropertyTrack::option(1));
            p.insert("echoes".into(), PropertyTrack::number(6.0));
            p.insert("decay".into(), PropertyTrack::number(0.88));
            p.insert("strength".into(), PropertyTrack::number(1.0));
            p.insert("threshold".into(), PropertyTrack::number(0.0));
        }
        "posterizetime-legacy" => {
            p.insert("frameRate".into(), PropertyTrack::number(8.0));
        }
        "smartmotionblur" => {
            p.insert("reconstruction".into(), PropertyTrack::option(0));
            p.insert("motionSensitivity".into(), PropertyTrack::number(70.0));
            p.insert("shutterAngle".into(), PropertyTrack::number(180.0));
            p.insert("shutterPhase".into(), PropertyTrack::number(-90.0));
            p.insert("samples".into(), PropertyTrack::number(16.0));
            p.insert("analysis".into(), PropertyTrack::option(0));
            p.insert("quality".into(), PropertyTrack::option(1));
            p.insert("amount".into(), PropertyTrack::number(0.5));
            p.insert("sensitivity".into(), PropertyTrack::number(70.0));
            p.insert("smoothness".into(), PropertyTrack::number(50.0));
            p.insert("maxDisplacement".into(), PropertyTrack::number(256.0));
            p.insert("view".into(), PropertyTrack::option(0));
        }
        "smart-motion-blur-lite" => {
            p.insert("qualityPresetVersion".into(), PropertyTrack::number(2.0));
            p.insert("quality".into(), PropertyTrack::option(1));
            p.insert("trackFrame".into(), PropertyTrack::option(0));
            p.insert("amount".into(), PropertyTrack::number(0.5));
            p.insert("sensitivity".into(), PropertyTrack::number(0.7));
        }
        "sglow" => {
            p.insert("brightness".into(), PropertyTrack::number(2.0));
            p.insert("color".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("threshold".into(), PropertyTrack::number(0.5));
            p.insert(
                "thresholdAddColor".into(),
                PropertyTrack::color([0.0, 0.0, 0.0]),
            );
            p.insert("show".into(), PropertyTrack::option(0));
            p.insert("glowWidth".into(), PropertyTrack::number(96.0));
            p.insert("widthX".into(), PropertyTrack::number(1.0));
            p.insert("widthY".into(), PropertyTrack::number(1.0));
            p.insert("widthRed".into(), PropertyTrack::number(1.0));
            p.insert("widthGreen".into(), PropertyTrack::number(1.2));
            p.insert("widthBlue".into(), PropertyTrack::number(1.4));
            p.insert("subpixel".into(), PropertyTrack::option(1));
            p.insert("edgeMode".into(), PropertyTrack::option(1));
            p.insert("expandBorders".into(), PropertyTrack::option(0));
            p.insert("combine".into(), PropertyTrack::option(2));
            p.insert("affectAlpha".into(), PropertyTrack::number(1.0));
            p.insert("glowFromAlpha".into(), PropertyTrack::number(0.0));
            p.insert("glowUnderSource".into(), PropertyTrack::number(0.0));
            p.insert("lightBackground".into(), PropertyTrack::number(0.0));
            p.insert("sourceOpacity".into(), PropertyTrack::number(1.0));
            p.insert("opacity".into(), PropertyTrack::option(1));
            p.insert("quality".into(), PropertyTrack::option(2));
            p.insert("engine".into(), PropertyTrack::option(1));
            p.insert("previewMatch".into(), PropertyTrack::option(1));
            p.insert("deband".into(), PropertyTrack::option(1));
            p.insert("atmosphereAmp".into(), PropertyTrack::number(0.0));
            p.insert("atmosphereFreq".into(), PropertyTrack::number(1.0));
            p.insert("atmosphereDetail".into(), PropertyTrack::number(0.6));
            p.insert("atmosphereSeed".into(), PropertyTrack::number(0.123));
            p.insert("atmosphereSpeed".into(), PropertyTrack::number(1.0));
            p.insert("atmosphereModel".into(), PropertyTrack::option(0));
            p.insert("timeMode".into(), PropertyTrack::option(0));
            p.insert("time".into(), PropertyTrack::number(0.0));
        }
        _ => return None,
    }
    Some(p)
}
