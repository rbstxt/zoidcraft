use super::*;

pub(crate) fn default_standard_params(id: &str) -> Option<BTreeMap<String, PropertyTrack>> {
    let mut p = BTreeMap::new();
    match id {
        "anamorphicflare" => {
            p.insert("amount".into(), PropertyTrack::number(1.0));
            p.insert("inner".into(), PropertyTrack::color([1.0, 0.0, 0.0]));
            p.insert("outer".into(), PropertyTrack::color([1.0, 0.0, 0.0]));
            p.insert("strength".into(), PropertyTrack::number(0.75));
            p.insert("radius".into(), PropertyTrack::number(0.8));
            p.insert("threshold".into(), PropertyTrack::number(0.4));
        }
        "bloom" => {
            p.insert("amount".into(), PropertyTrack::number(1.0));
            p.insert("inner".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("outer".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("strength".into(), PropertyTrack::number(0.75));
            p.insert("radius".into(), PropertyTrack::number(0.8));
            p.insert("threshold".into(), PropertyTrack::number(0.4));
            p.insert("soften".into(), PropertyTrack::number(0.01));
            p.insert("blendThreshold".into(), PropertyTrack::number(0.4));
            p.insert("blendSoften".into(), PropertyTrack::number(0.5));
        }
        "boxblur" | "gaussianblur" | "sharpen" => {
            p.insert("delta".into(), PropertyTrack::number(1.0));
        }
        "brightnesscontrast" => {
            p.insert("brightness".into(), PropertyTrack::number(0.0));
            p.insert("contrast".into(), PropertyTrack::number(1.0));
        }
        "chromakey" => {
            p.insert(
                "backgroundColor".into(),
                PropertyTrack::color([0.157, 0.776, 0.129]),
            );
            p.insert("weights".into(), PropertyTrack::vec3([4.0, 1.0, 2.0]));
            p.insert("soften".into(), PropertyTrack::number(0.5));
            p.insert("invert".into(), PropertyTrack::option(0));
            p.insert("mask".into(), PropertyTrack::option(0));
        }
        "colorcorrection" => {
            p.insert("powRGB".into(), PropertyTrack::vec3([1.0, 1.0, 1.0]));
            p.insert("mulRGB".into(), PropertyTrack::vec3([0.8, 0.8, 0.8]));
            p.insert("addRGB".into(), PropertyTrack::vec3([0.08, 0.08, 0.08]));
        }
        "colorgrading" => {
            p.insert("shadows".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("midtones".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("highlights".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
        }
        "colorize" => {
            p.insert("color".into(), PropertyTrack::color([1.0, 0.0, 0.0]));
            p.insert("amount".into(), PropertyTrack::number(1.0));
        }
        "coloroverlay" => {
            p.insert("color".into(), PropertyTrack::color([1.0, 1.0, 1.0]));
            p.insert("opacity".into(), PropertyTrack::number(1.0));
            p.insert("blending".into(), PropertyTrack::list("BLEND_SRC_OVER"));
        }
        "crop" => {
            p.insert("left".into(), PropertyTrack::number(0.0));
            p.insert("top".into(), PropertyTrack::number(0.0));
            p.insert("right".into(), PropertyTrack::number(0.0));
            p.insert("bottom".into(), PropertyTrack::number(0.0));
        }
        "cubelut" => {
            p.insert("lut".into(), PropertyTrack::asset(None));
        }
        "directionalblur" => {
            p.insert("delta".into(), PropertyTrack::number(1.0));
            p.insert("direction".into(), PropertyTrack::number(0.0));
        }
        "displacementmap" => {
            p.insert("texture".into(), PropertyTrack::asset(None));
            p.insert("displacementOffset".into(), PropertyTrack::vec2([0.0, 0.0]));
            p.insert("uDisplacement".into(), PropertyTrack::vec3([1.0, 0.0, 0.0]));
            p.insert("vDisplacement".into(), PropertyTrack::vec3([1.0, 0.0, 0.0]));
            p.insert("amount".into(), PropertyTrack::number(0.1));
            p.insert("offset".into(), PropertyTrack::vec2([0.0, 0.0]));
            p.insert("scale".into(), PropertyTrack::vec2([1.0, 1.0]));
            p.insert("rotation".into(), PropertyTrack::number(0.0));
            p.insert("wrap".into(), PropertyTrack::option(2));
        }
        "duplicate" => {
            p.insert("offset".into(), PropertyTrack::vec2([0.0, 0.0]));
            p.insert("multiplier".into(), PropertyTrack::vec2([3.0, 3.0]));
            p.insert("rotation".into(), PropertyTrack::number(0.0));
            p.insert("repeat".into(), PropertyTrack::option(0));
        }
        "edgedetection" => {
            p.insert("amount".into(), PropertyTrack::number(1.0));
        }
        "exposure" => {
            p.insert("exposure".into(), PropertyTrack::number(0.0));
            p.insert("gamma".into(), PropertyTrack::number(0.0));
        }
        "fisheye" => {
            p.insert("amount".into(), PropertyTrack::number(25.0));
        }
        "flip" => {
            p.insert("horizontal".into(), PropertyTrack::option(1));
            p.insert("vertical".into(), PropertyTrack::option(0));
        }
        "fxaa" | "negative" | "technicolor" => {}
        "glitch" => {
            p.insert("time".into(), PropertyTrack::number_with_expr(0.5, "time"));
            p.insert("amount".into(), PropertyTrack::number(0.4));
            p.insert("offset".into(), PropertyTrack::number(0.1));
            p.insert("speed".into(), PropertyTrack::number(4.0));
        }
        "gradientoverlay" => {
            p.insert(
                "gradient".into(),
                PropertyTrack::gradient(vec![
                    GradientStop {
                        position: 0.0,
                        color: "rgba(60, 180, 255, 1.0)".to_owned(),
                    },
                    GradientStop {
                        position: 1.0,
                        color: "rgba(255, 90, 200, 1.0)".to_owned(),
                    },
                ]),
            );
            p.insert("gradientType".into(), PropertyTrack::option(0));
            p.insert("offset".into(), PropertyTrack::vec2([0.0, 0.0]));
            p.insert("scale".into(), PropertyTrack::vec2([1.0, 1.0]));
            p.insert("rotation".into(), PropertyTrack::number(0.0));
            p.insert("opacity".into(), PropertyTrack::number(1.0));
            p.insert("blending".into(), PropertyTrack::list("BLEND_SRC_OVER"));
        }
        "grayscale" => {
            p.insert("saturation".into(), PropertyTrack::number(1.0));
        }
        "hueshift" => {
            p.insert("amount".into(), PropertyTrack::number(0.5));
        }
        "lumakey" => {
            p.insert("threshold".into(), PropertyTrack::number(0.5));
            p.insert("soften".into(), PropertyTrack::number(0.1));
            p.insert("invert".into(), PropertyTrack::option(0));
            p.insert("mask".into(), PropertyTrack::option(0));
        }
        "mask" => {
            p.insert("mode".into(), PropertyTrack::option(0));
            p.insert("position".into(), PropertyTrack::vec2([0.0, 0.0]));
            p.insert("size".into(), PropertyTrack::vec2([250.0, 250.0]));
            p.insert("rotation".into(), PropertyTrack::number(0.0));
            p.insert("invert".into(), PropertyTrack::option(0));
            p.insert("feather".into(), PropertyTrack::number(0.1));
            p.insert("opacity".into(), PropertyTrack::number(1.0));
        }
        "mirror" => {
            p.insert("mode".into(), PropertyTrack::option(0));
        }
        "overlay" => {
            p.insert("texture".into(), PropertyTrack::asset(None));
            p.insert("repeat".into(), PropertyTrack::option(1));
            p.insert("offset".into(), PropertyTrack::vec2([0.0, 0.0]));
            p.insert("scale".into(), PropertyTrack::vec2([1.0, 1.0]));
            p.insert("rotation".into(), PropertyTrack::number(0.0));
            p.insert("opacity".into(), PropertyTrack::number(1.0));
            p.insert("blending".into(), PropertyTrack::list("BLEND_SRC_OVER"));
        }
        "pixelated" => {
            p.insert("size".into(), PropertyTrack::vec2([16.0, 9.0]));
        }
        "pixelsort" => {
            p.insert("threshold".into(), PropertyTrack::number(0.5));
            p.insert("direction".into(), PropertyTrack::option(0));
            p.insert("reverse".into(), PropertyTrack::option(0));
            p.insert("affect".into(), PropertyTrack::option(0));
        }
        "posterize" => {
            p.insert("gamma".into(), PropertyTrack::number(0.6));
            p.insert("regions".into(), PropertyTrack::number(8.0));
        }
        "pulse" => {
            p.insert("time".into(), PropertyTrack::number_with_expr(0.5, "time"));
            p.insert("amplitude".into(), PropertyTrack::number(300.0));
            p.insert("size".into(), PropertyTrack::number(0.5));
        }
        "radialblur" => {
            p.insert("density".into(), PropertyTrack::number(0.5));
            p.insert("dither".into(), PropertyTrack::number(0.5));
            p.insert("decay".into(), PropertyTrack::number(0.9));
            p.insert("center".into(), PropertyTrack::vec2([0.0, 0.0]));
            p.insert("overbright".into(), PropertyTrack::option(0));
            p.insert("weight".into(), PropertyTrack::number(0.2));
        }
        "rgbshift" => {
            p.insert("amount".into(), PropertyTrack::number(10.0));
            p.insert("angle".into(), PropertyTrack::number(0.0));
        }
        "scanlines" => {
            p.insert("color".into(), PropertyTrack::color([0.0, 0.0, 0.0]));
            p.insert("opacity".into(), PropertyTrack::number(1.0));
            p.insert("thickness".into(), PropertyTrack::number(6.0));
            p.insert("offset".into(), PropertyTrack::number(0.0));
            p.insert("feather".into(), PropertyTrack::number(0.25));
            p.insert("angle".into(), PropertyTrack::number(FRAC_PI_2));
        }
        "shake" => {
            p.insert("amplitude".into(), PropertyTrack::number(0.01));
            p.insert("speed".into(), PropertyTrack::number(15.0));
            p.insert("zoom".into(), PropertyTrack::number(100.0));
            p.insert("wrap".into(), PropertyTrack::option(2));
            p.insert("shake.mode".into(), PropertyTrack::option(1));
            p.insert(
                "shake.amplitude".into(),
                PropertyTrack::vec4([1000.0, 1000.0, 1000.0, 10.0]),
            );
            p.insert(
                "shake.frequency".into(),
                PropertyTrack::vec4([0.6, 0.8, 0.7, 0.9]),
            );
            p.insert(
                "shake.phase".into(),
                PropertyTrack::vec4([0.0, 11.0, 20.0, 31.0]),
            );
            p.insert(
                "shake.noise".into(),
                PropertyTrack::vec4([0.9, 0.9, 0.9, 0.55]),
            );
            p.insert(
                "shake.smooth".into(),
                PropertyTrack::vec4([1.0, 1.0, 1.0, 1.0]),
            );
        }
        "shutter" => {
            p.insert("mode".into(), PropertyTrack::option(1));
            p.insert("color".into(), PropertyTrack::color([0.0, 0.0, 0.0]));
            p.insert("opacity".into(), PropertyTrack::number(1.0));
            p.insert("covered".into(), PropertyTrack::number(0.25));
            p.insert("angle".into(), PropertyTrack::number(FRAC_PI_2));
            p.insert("fade".into(), PropertyTrack::number(0.001));
        }
        "static" => {
            p.insert("size".into(), PropertyTrack::number(1.0));
            p.insert("amount".into(), PropertyTrack::number(0.5));
            p.insert("blending".into(), PropertyTrack::option(1));
        }
        "swirl" => {
            p.insert("angle".into(), PropertyTrack::number(0.2));
        }
        "transform" => {
            p.insert("cameraType".into(), PropertyTrack::option(0));
            p.insert(
                "cameraPosition".into(),
                PropertyTrack::vec3([0.0, 0.0, 0.0]),
            );
            p.insert(
                "cameraRotation".into(),
                PropertyTrack::vec3([0.0, 0.0, 0.0]),
            );
            p.insert("imagePosition".into(), PropertyTrack::vec3([0.0, 0.0, 0.0]));
            p.insert("imageRotation".into(), PropertyTrack::vec3([0.0, 0.0, 0.0]));
            p.insert("imageScale".into(), PropertyTrack::vec2([1.0, 1.0]));
            p.insert("uvScale".into(), PropertyTrack::vec2([1.0, 1.0]));
            p.insert("wrap".into(), PropertyTrack::option(0));
        }
        "wavy" => {
            p.insert("amount".into(), PropertyTrack::number(3.0));
            p.insert("size".into(), PropertyTrack::number(25.0));
            p.insert("time".into(), PropertyTrack::number(0.0));
            p.insert("angle".into(), PropertyTrack::number(0.0));
        }
        _ => return None,
    }
    Some(p)
}
