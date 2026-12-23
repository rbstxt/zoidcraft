use super::*;

/// Packs `EffectUniforms` for any of the 44 standard effects or 12 plugin effects.
#[must_use]
pub fn pack_effect_uniforms(
    effect_id: &str,
    params: &EffectParams,
    has_aux: bool,
    has_aux2: bool,
) -> EffectUniforms {
    let mut u = EffectUniforms::from_params(params);
    let res_scale =
        if let Some(EffectParamValue::Vec2(seq)) = params.values.get("_sequenceResolution") {
            [
                (params.resolution[0].max(1.0) / seq[0].max(1.0)).max(1e-3),
                (params.resolution[1].max(1.0) / seq[1].max(1.0)).max(1e-3),
            ]
        } else {
            [1.0, 1.0]
        };
    match canonical_effect_id(effect_id) {
        "brightnesscontrast" => {
            u.p0 = [
                params.float_or("brightness", 0.0),
                params.float_or("contrast", 1.0),
                0.0,
                0.0,
            ];
        }
        "chromakey" => {
            let bg = params.vec3_or("backgroundColor", [0.157, 0.776, 0.129]);
            let w = params.vec3_or("weights", [4.0, 1.0, 2.0]);
            u.c0 = [bg[0], bg[1], bg[2], 1.0];
            u.p0 = [w[0], w[1], w[2], params.float_or("soften", 0.5)];
            let inv = u32::from(params.bool_or("invert", false));
            let msk = u32::from(params.bool_or("mask", false));
            u.flags = inv | (msk << 1);
        }
        "colorcorrection" => {
            let pw = params.vec3_or("powRGB", [1.0, 1.0, 1.0]);
            let ml = params.vec3_or("mulRGB", [0.8, 0.8, 0.8]);
            let ad = params.vec3_or("addRGB", [0.08, 0.08, 0.08]);
            u.p0 = [pw[0], pw[1], pw[2], 0.0];
            u.p1 = [ml[0], ml[1], ml[2], 0.0];
            u.p2 = [ad[0], ad[1], ad[2], 0.0];
        }
        "colorgrading" => {
            let sh = params.vec3_or("shadows", [1.0, 1.0, 1.0]);
            let md = params.vec3_or("midtones", [1.0, 1.0, 1.0]);
            let hi = params.vec3_or("highlights", [1.0, 1.0, 1.0]);
            u.c0 = [sh[0], sh[1], sh[2], 1.0];
            u.c1 = [md[0], md[1], md[2], 1.0];
            u.c2 = [hi[0], hi[1], hi[2], 1.0];
        }
        "colorize" => {
            let col = params.vec3_or("color", [1.0, 0.0, 0.0]);
            u.c0 = [col[0], col[1], col[2], 1.0];
            u.p0 = [params.float_or("amount", 1.0), 0.0, 0.0, 0.0];
        }
        "coloroverlay" => {
            let col = params.vec3_or("color", [1.0, 1.0, 1.0]);
            u.c0 = [col[0], col[1], col[2], 1.0];
            u.p0 = [params.float_or("opacity", 1.0), 0.0, 0.0, 0.0];
            u.mode = parse_blend_mode(params.values.get("blending"));
        }
        "cubelut" => {
            let dmin = params.vec3_or("domainMin", [0.0, 0.0, 0.0]);
            let dmax = params.vec3_or("domainMax", [1.0, 1.0, 1.0]);
            u.p0 = [dmin[0], dmin[1], dmin[2], 0.0];
            u.p1 = [dmax[0], dmax[1], dmax[2], 0.0];
            match params.values.get("lut") {
                Some(EffectParamValue::Lut1D(entries)) => {
                    u.mode = 0;
                    u.p2 = [entries.len().max(2) as f32, 0.0, 0.0, 0.0];
                }
                Some(EffectParamValue::Lut3D { size, .. }) => {
                    u.mode = 1;
                    u.p2 = [(*size).max(2) as f32, 0.0, 0.0, 0.0];
                }
                _ => {
                    u.mode = 0;
                    u.p2 = [2.0, 0.0, 0.0, 0.0];
                }
            }
        }
        "exposure" => {
            u.p0 = [
                params.float_or("exposure", 0.0),
                params.float_or("gamma", 0.0),
                0.0,
                0.0,
            ];
        }
        "gradientoverlay" => {
            let off = params.vec2_or("offset", [0.0, 0.0]);
            let sc = params.vec2_or("scale", [1.0, 1.0]);
            let rot = params.float_or("rotation", 0.0);
            let (m0, m1) = compute_gradient_uv_transform(off, sc, rot, u.resolution);
            u.mode = parse_blend_mode(params.values.get("blending"));
            u.extra = params.int_or("gradientType", 0).clamp(0, 4) as u32;
            u.p0 = [off[0], off[1], sc[0], sc[1]];
            u.p1 = [rot, params.float_or("opacity", 1.0), 0.0, 0.0];
            u.m0 = m0;
            u.m1 = m1;
        }
        "grayscale" => {
            u.p0 = [params.float_or("saturation", 1.0), 0.0, 0.0, 0.0];
        }
        "hueshift" => {
            u.p0 = [params.float_or("amount", 0.5), 0.0, 0.0, 0.0];
        }
        "lumakey" => {
            u.p0 = [
                params.float_or("threshold", 0.5),
                params.float_or("soften", 0.1),
                0.0,
                0.0,
            ];
            let inv = u32::from(params.bool_or("invert", false));
            let msk = u32::from(params.bool_or("mask", false));
            u.flags = inv | (msk << 1);
        }
        "mask" => {
            let pscale = params.vec2_or("_previewScale", [1.0, 1.0]);
            let pos = params.vec2_or("position", [0.0, 0.0]);
            let sz = params.vec2_or("size", [250.0, 250.0]);
            u.mode = params.int_or("mode", 0).clamp(0, 1) as u32;
            u.flags = u32::from(params.bool_or("invert", false));
            u.p0 = [
                pos[0] * pscale[0],
                pos[1] * pscale[1],
                sz[0] * pscale[0],
                sz[1] * pscale[1],
            ];
            u.p1 = [
                params.float_or("rotation", 0.0),
                params.float_or("feather", 0.1),
                params.float_or("opacity", 1.0),
                0.0,
            ];
        }
        "negative" | "technicolor" | "fxaa" => {}
        "overlay" => {
            let off = params.vec2_or("offset", [0.0, 0.0]);
            let sc = params.vec2_or("scale", [1.0, 1.0]);
            let rot = params.float_or("rotation", 0.0);
            let (m0, m1) = compute_overlay_uv_transform(off, sc, rot, u.resolution);
            u.mode = parse_blend_mode(params.values.get("blending"));
            let rep = u32::from(params.bool_or("repeat", true));
            u.flags = rep | (u32::from(has_aux) << 1);
            u.p0 = [off[0], off[1], sc[0], sc[1]];
            u.p1 = [rot, params.float_or("opacity", 1.0), 0.0, 0.0];
            u.m0 = m0;
            u.m1 = m1;
        }
        "posterize" => {
            u.p0 = [
                params.float_or("gamma", 0.6),
                params.float_or("regions", 8.0),
                0.0,
                0.0,
            ];
        }
        "directionalblur" => {
            u.p0 = [
                params.float_or("delta", 1.0),
                params.float_or("direction", 0.0),
                0.0,
                0.0,
            ];
        }
        "edgedetection" => {
            u.p0 = [params.float_or("amount", 1.0), 0.0, 0.0, 0.0];
        }
        "glitch" => {
            u.p0 = [
                params.float_or("time", params.time),
                params.float_or("amount", 0.4),
                params.float_or("offset", 0.1),
                params.float_or("speed", 4.0),
            ];
        }
        "radialblur" => {
            let center = params.vec2_or("center", [0.0, 0.0]);
            u.p0 = [
                params.float_or("density", 0.5),
                params.float_or("dither", 0.5),
                params.float_or("decay", 0.9),
                params.float_or("weight", 0.2),
            ];
            u.p1 = [center[0], center[1], 0.0, 0.0];
            u.flags = u32::from(params.bool_or("overbright", false));
        }
        "rgbshift" => {
            u.p0 = [
                params.float_or("amount", 10.0),
                params.float_or("angle", 0.0),
                0.0,
                0.0,
            ];
        }
        "scanlines" => {
            let col = params.vec3_or("color", [0.0, 0.0, 0.0]);
            u.c0 = [col[0], col[1], col[2], 1.0];
            u.p0 = [
                params.float_or("opacity", 1.0),
                params.float_or("thickness", 1.0),
                params.float_or("offset", 0.0),
                params.float_or("feather", 0.25),
            ];
            u.p1 = [params.float_or("angle", FRAC_PI_2), 0.0, 0.0, 0.0];
        }
        "sharpen" => {
            u.p0 = [params.float_or("delta", 1.0), 0.0, 0.0, 0.0];
        }
        "shutter" => {
            let col = params.vec3_or("color", [0.0, 0.0, 0.0]);
            u.mode = params.int_or("mode", 1).clamp(0, 2) as u32;
            u.c0 = [col[0], col[1], col[2], 1.0];
            u.p0 = [
                params.float_or("opacity", 1.0),
                params.float_or("covered", 0.25),
                params.float_or("angle", FRAC_PI_2),
                params.float_or("fade", 0.001),
            ];
        }
        "static" => {
            u.mode = params.int_or("blending", 1).clamp(0, 3) as u32;
            u.p0 = [
                params.float_or("size", 1.0),
                params.float_or("amount", 0.5),
                0.0,
                0.0,
            ];
        }
        "vignette" => {
            let col = params.vec3_or("color", [0.0, 0.0, 0.0]);
            let center = params.vec2_or("center", [0.5, 0.5]);
            u.c0 = [col[0], col[1], col[2], 1.0];
            let has_cm3_params = (params.values.contains_key("offset")
                || params.values.contains_key("darkness"))
                && !params.values.contains_key("radius")
                && !params.values.contains_key("strength")
                && !params.values.contains_key("amount");
            if has_cm3_params {
                u.mode = 1;
                u.p0 = [
                    center[0],
                    center[1],
                    params.float_or("offset", 1.0).max(0.0),
                    params.float_or("darkness", 1.0).clamp(0.0, 4.0),
                ];
            } else {
                let radius = params
                    .float_or("radius", params.float_or("size", 0.75))
                    .clamp(0.0, 2.0);
                let softness = params
                    .float_or(
                        "softness",
                        params.float_or("feather", params.float_or("falloff", 0.45)),
                    )
                    .max(1e-3);
                let strength = params
                    .float_or(
                        "strength",
                        params.float_or("amount", params.float_or("opacity", 0.65)),
                    )
                    .clamp(0.0, 1.0);
                let aspect_mul = params
                    .float_or("roundness", params.float_or("aspect", 1.0))
                    .clamp(0.05, 4.0);
                u.mode = 0;
                u.p0 = [center[0], center[1], radius, softness];
                u.p1 = [strength, aspect_mul, 0.0, 0.0];
            }
        }
        "crop" => {
            u.p0 = [
                params.float_or("left", 0.0),
                params.float_or("top", 0.0),
                params.float_or("right", 0.0),
                params.float_or("bottom", 0.0),
            ];
        }
        "displacementmap" => {
            let doff = params.vec2_or("displacementOffset", [0.0, 0.0]);
            let off = params.vec2_or("offset", [0.0, 0.0]);
            let sc = params.vec2_or("scale", [1.0, 1.0]);
            let rot = params.float_or("rotation", 0.0);
            let ud = params.vec3_or("uDisplacement", [1.0, 0.0, 0.0]);
            let vd = params.vec3_or("vDisplacement", [1.0, 0.0, 0.0]);
            let (m0, m1) = compute_overlay_uv_transform(off, sc, rot, u.resolution);
            u.mode = params.int_or("wrap", 2).clamp(0, 2) as u32;
            u.flags = u32::from(has_aux);
            u.p0 = [doff[0], doff[1], params.float_or("amount", 0.1), rot];
            u.p1 = [off[0], off[1], sc[0], sc[1]];
            u.p2 = [ud[0], ud[1], ud[2], 0.0];
            u.p3 = [vd[0], vd[1], vd[2], 0.0];
            u.m0 = m0;
            u.m1 = m1;
        }
        "duplicate" => {
            let off = params.vec2_or("offset", [0.0, 0.0]);
            let mult = params.vec2_or("multiplier", [3.0, 3.0]);
            let rot = params.float_or("rotation", 0.0);
            let (m0, m1) = compute_duplicate_uv_transform(off, mult, rot, u.resolution);
            u.mode = (params.int_or("repeat", 0).clamp(0, 1) as u32) + 1;
            u.p0 = [off[0], off[1], mult[0], mult[1]];
            u.p1 = [rot, 0.0, 0.0, 0.0];
            u.m0 = m0;
            u.m1 = m1;
        }
        "fisheye" => {
            u.p0 = [params.float_or("amount", 25.0), 0.0, 0.0, 0.0];
        }
        "flip" => {
            let h = u32::from(params.bool_or("horizontal", true));
            let v = u32::from(params.bool_or("vertical", false));
            u.flags = h | (v << 1);
        }
        "mirror" => {
            u.mode = params.int_or("mode", 0).clamp(0, 7) as u32;
        }
        "pixelated" => {
            let sz = params.vec2_or("size", [16.0, 9.0]);
            u.p0 = [
                (sz[0] * res_scale[0]).max(1.0),
                (sz[1] * res_scale[1]).max(1.0),
                0.0,
                0.0,
            ];
        }
        "pixelsort" => {
            let dir = u32::from(params.int_or("direction", 0) != 0);
            let rev = u32::from(params.bool_or("reverse", false));
            let aff = u32::from(params.int_or("affect", 0) != 0);
            u.flags = dir | (rev << 1) | (aff << 2);
            u.p0 = [params.float_or("threshold", 1.0), 0.0, 0.0, 0.0];
        }
        "pulse" => {
            u.p0 = [
                params.float_or("time", 0.0),
                params.float_or("amplitude", 300.0),
                params.float_or("size", 0.5),
                0.0,
            ];
        }
        "shake" => {
            u.mode = params.int_or("wrap", 2).clamp(0, 2) as u32;
            if let Some((h_inv, depth_plane)) = compute_shake_inverse_homography(params) {
                u.flags = 1;
                u.p0 = [h_inv[0][0], h_inv[0][1], h_inv[0][2], 0.0];
                u.p1 = [h_inv[1][0], h_inv[1][1], h_inv[1][2], 0.0];
                u.p2 = [h_inv[2][0], h_inv[2][1], h_inv[2][2], 0.0];
                u.p4 = depth_plane;
            } else {
                u.flags = 0;
            }
        }
        "swirl" => {
            u.p0 = [params.float_or("angle", 0.2), 0.0, 0.0, 0.0];
        }
        "transform" => {
            let uv_scale = params.vec2_or("uvScale", [1.0, 1.0]);
            // CM3 transform.js: 0 = tile -> wrap_uv 1u, 1 = reflect -> wrap_uv 2u
            let wrap_idx = match params.values.get("wrap") {
                Some(EffectParamValue::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
                    "reflect" | "mirror" | "mirrored" | "1" => 1u32,
                    _ => 0u32,
                },
                _ => params.int_or("wrap", 0).clamp(0, 1) as u32,
            };
            u.mode = wrap_idx + 1;
            u.p3 = [uv_scale[0], uv_scale[1], 0.0, 0.0];
            if let Some((h_inv, depth_plane)) = compute_transform_inverse_homography(params) {
                u.flags = 1;
                u.p0 = [h_inv[0][0], h_inv[0][1], h_inv[0][2], 0.0];
                u.p1 = [h_inv[1][0], h_inv[1][1], h_inv[1][2], 0.0];
                u.p2 = [h_inv[2][0], h_inv[2][1], h_inv[2][2], 0.0];
                u.p4 = depth_plane;
            } else {
                u.flags = 0;
            }
        }
        "wavy" => {
            u.p0 = [
                params.float_or("amount", 3.0),
                params.float_or("size", 25.0),
                params.float_or("time", 0.0),
                params.float_or("angle", 0.0),
            ];
        }
        // Zoidium plugin GPU effects
        "colorcurves" => {
            let (has_lut, lut_size) = match params.values.get("lut") {
                Some(EffectParamValue::Lut1D(entries)) if !entries.is_empty() => {
                    (true, entries.len().max(2) as f32)
                }
                _ => (
                    has_aux || params.string("curves").is_some(),
                    params.float_or("lutSize", 256.0),
                ),
            };
            let affect_alpha = u32::from(params.bool_or("affectAlpha", false));
            u.flags = affect_alpha | (u32::from(has_lut) << 1);
            u.p0 = [lut_size, params.float_or("mix", 1.0), 0.0, 0.0];
        }
        "radialblurspin" => {
            let center = params.vec2_or("center", [0.5, 0.5]);
            let density = if params.values.contains_key("density") {
                params.float_or("density", 0.5)
            } else if params.values.contains_key("amount") {
                params.float_or("amount", 10.0) * 0.05
            } else if params.values.contains_key("angle") {
                params.float_or("angle", 10.0) * 0.05
            } else if params.values.contains_key("strength") {
                params.float_or("strength", 0.5)
            } else {
                0.5
            };
            let dither = params.float_or("dither", 0.5);
            let decay = params.float_or("decay", 0.9);
            let weight = params.float_or("weight", 0.2);
            u.flags = u32::from(params.bool_or("overbright", false));
            u.p0 = [center[0], center[1], density, dither];
            u.p1 = [decay, weight, 0.0, 0.0];
        }
        "vhs" => {
            // Supports ALL 29 Zoidium vhs-shaders.js parameters + legacy aliases
            let amount = params.float_or("amount", 1.0);
            let persistence = params.float_or("persistence", 0.35);
            let signal_str = if params.values.contains_key("signalStrength") {
                params.float_or("signalStrength", 0.0)
            } else {
                params.float_or("chromaBleed", 0.0)
            };
            let color_stripes = params.float_or("colorStripes", 0.0);
            let chroma_crawl = params.float_or("chromaCrawl", 0.0);
            let chroma_loss = if params.values.contains_key("chromaLoss") {
                params.float_or("chromaLoss", 0.0)
            } else {
                params.float_or("chromaBleed", 0.0) * 0.5
            };
            let flicker = params.float_or("flicker", 0.0);
            let vhs_sharpen = params.float_or("vhsSharpen", 0.0);
            let interlace = params.float_or("interlace", 0.3);
            let static_warp = if params.values.contains_key("staticWarp") {
                params.float_or("staticWarp", 0.0)
            } else {
                params.float_or("noise", 0.15)
            };
            let fast_forward = params.float_or("fastForward", 0.0);
            let tracking = if params.values.contains_key("tracking") {
                params.float_or("tracking", 0.0)
            } else if params.values.contains_key("headSwitch") {
                params.float_or("headSwitch", 0.25) * 0.5
            } else {
                0.0
            };
            let aniso_warp = params.float_or("anisotropyWarp", 0.0);
            let rgb_split = params.float_or("rgbSplit", 0.25);
            let tear = params.float_or("tear", 0.0);
            let hum_bar = params.float_or("humBar", 0.0);
            let blue_screen = params.float_or("blueScreen", 0.0);
            let skew = params.float_or("skew", 0.0);
            let crease = params.float_or("crease", 0.0);
            let ghost = params.float_or("ghost", 0.0);
            let osd = if params.values.contains_key("osd") {
                params.float_or("osd", 0.0)
            } else if params.bool_or("showTimestamp", false) {
                1.0
            } else {
                0.0
            };
            let noise_evo = params.float_or("noiseEvo", 0.35);
            let noise_op = params.float_or("noiseOpacity", 0.75);
            let blinds = if params.values.contains_key("blinds") {
                params.float_or("blinds", 0.0)
            } else {
                params.float_or("scanlines", 0.0)
            };
            let snow_dots = params.float_or("snowDots", 0.0);
            let speed_dots = params.float_or("speedDots", 0.0);
            let aniso_snow = params.float_or("anisoSnow", 0.0);
            let jitter_x = if params.values.contains_key("jitterX") {
                params.float_or("jitterX", 0.0)
            } else if params.values.contains_key("trackingJitter") {
                params.float_or("trackingJitter", 0.2)
            } else {
                params.float_or("jitter", 0.0)
            };
            let jitter_y = params.float_or("jitterY", 0.0);
            let roll = params.float_or("roll", 0.0);
            let roll_speed = params.float_or("rollSpeed", 0.5);
            let glitch_seed = if params.values.contains_key("glitchSeed") {
                params.float_or("glitchSeed", 0.0)
            } else {
                params.float_or("seed", 0.0)
            };
            let time_mode = params.int_or("timeMode", 1);
            let manual_time = params.float_or("time", 0.0);
            u.time = if time_mode == 0 {
                manual_time
            } else {
                params.time + manual_time
            };

            u.flags = u32::from(has_aux);
            u.p0 = [amount, persistence, signal_str, color_stripes];
            u.p1 = [chroma_crawl, chroma_loss, flicker, vhs_sharpen];
            u.p2 = [interlace, static_warp, fast_forward, tracking];
            u.p3 = [aniso_warp, rgb_split, tear, hum_bar];
            u.p4 = [blue_screen, skew, crease, ghost];
            u.p5 = [osd, noise_evo, noise_op, blinds];
            u.p6 = [snow_dots, speed_dots, aniso_snow, jitter_x];
            u.p7 = [jitter_y, roll, roll_speed, glitch_seed];
        }
        "jpegdamage" => {
            let has_sapphire = params.values.contains_key("resFactor")
                || params.values.contains_key("scaleLights")
                || params.values.contains_key("errRate")
                || params.values.contains_key("allFreq");
            let q_default = if has_sapphire { 0.1 } else { 25.0 };
            let q = params.float_or("quality", q_default);
            let q_norm = if q > 1.0 { q / 100.0 } else { q }.clamp(0.01, 1.0);
            let raw_res_factor = params.float_or("resFactor", 1.0);
            let res_rel_x = params.float_or("resRelX", 1.0).clamp(0.1, 8.0);
            // Zoidium `jpegdamage.js`: `resFactor` in `1..=8` is a downsampling divisor (`lowX = W / (resFactor * resRelX)`).
            // Retain legacy `< 1.0` multiplier compatibility for older saved presets.
            let (low_w, low_h, res_factor) = if raw_res_factor >= 1.0 {
                let rf = raw_res_factor.clamp(1.0, 16.0);
                let lw = (u.resolution[0] / (rf * res_rel_x))
                    .round()
                    .clamp(8.0, u.resolution[0].max(8.0));
                let lh = (u.resolution[1] / rf)
                    .round()
                    .clamp(8.0, u.resolution[1].max(8.0));
                (lw, lh, rf)
            } else {
                let rf = raw_res_factor.clamp(0.05, 1.0);
                let lw = (u.resolution[0] * rf * res_rel_x)
                    .round()
                    .clamp(8.0, u.resolution[0].max(8.0));
                let lh = (u.resolution[1] * rf)
                    .round()
                    .clamp(8.0, u.resolution[1].max(8.0));
                (lw, lh, rf)
            };
            let time_mode = params.int_or("timeMode", 1);
            let manual_time = params.float_or("time", 0.0);
            let eff_time = if time_mode == 0 {
                manual_time
            } else {
                params.time + manual_time
            };
            u.p0 = [
                q_norm,
                params.float_or("amount", 1.0),
                res_factor,
                res_rel_x,
            ];
            u.p1 = [
                params.float_or("allFreq", 1.0),
                params.float_or("xFreq", 1.0),
                params.float_or("yFreq", 1.0),
                params.float_or("lowFreq", 1.0),
            ];
            u.p2 = [
                params.float_or("midFreq", 1.0),
                params.float_or("highFreq", 1.0),
                params.float_or("affectLuma", 1.0),
                params.float_or("affectChroma", 1.0),
            ];
            u.p3 = [
                params.float_or("errRate", 0.0),
                params.float_or("errDensity", 0.5),
                params.float_or("errAmp", 1.0),
                params.float_or("errCoherence", 0.5),
            ];
            u.p4 = [
                params.float_or("jitterFrames", 0.0),
                params.float_or("randSeed", 0.0),
                params.float_or("scaleLights", 1.0),
                params.float_or("offsetDarks", 0.0),
            ];
            u.p5 = [params.float_or("saturation", 1.0), low_w, low_h, eff_time];
        }
        "datamosh" => {
            let motion_mode = if params.values.contains_key("motion") {
                params.int_or("motion", 0)
            } else if params.values.contains_key("motionFamily") {
                params.int_or("motionFamily", 0)
            } else {
                params.int_or("mode", 0)
            };
            let algorithm = if params.values.contains_key("algorithm") {
                params.float_or("algorithm", 0.0)
            } else {
                params.float_or("lookMode", 0.0)
            };
            let bs = params.float_or("blockSize", 16.0).clamp(2.0, 128.0);
            let spacing = params.float_or("spacing", 4.0).clamp(1.0, 32.0);
            // Zoidium `datamosh.js`: `interval` is in frames (`2..240`, default `30`).
            let interval_frames = params.float_or("interval", 30.0).max(1.0);
            let time_mode = params.int_or("timeMode", 1);
            let manual_time = params.float_or("time", 0.0);
            let eff_time = if time_mode == 0 {
                manual_time
            } else {
                params.time + manual_time
            };
            let segment = (params.frame / interval_frames).floor();
            u.mode = motion_mode.clamp(0, 8) as u32;
            u.flags = u32::from(has_aux) | (u32::from(has_aux2) << 1);
            u.p0 = [
                params.float_or("amount", 0.8),
                params.float_or("intensity", 1.0),
                bs,
                params.float_or("seed", 1.0),
            ];
            u.p1 = [
                algorithm,
                params.float_or("hold", 0.0),
                params.float_or("speed", 1.0),
                params.float_or("acceleration", 0.25),
            ];
            u.p2 = [
                params.float_or("blend", 0.85),
                params.float_or("threshold", 0.08),
                interval_frames,
                params.float_or("samples", 4.0),
            ];
            u.p3 = [bs, spacing, segment, eff_time];
        }
        "tracery" => {
            let key = params.vec3_or("keyColor", [1.0, 1.0, 1.0]);
            let box_col = if params.values.contains_key("boxColor") {
                params.vec3_or("boxColor", [0.2, 0.9, 1.0])
            } else {
                params.vec3_or("accentColor", [0.2, 0.9, 1.0])
            };
            let marker_col = params.vec3_or("markerColor", box_col);
            let line_col = params.vec3_or("lineColor", box_col);
            let blur_raw = if params.values.contains_key("blurStrength") {
                params.float_or("blurStrength", 5.0).max(0.0)
            } else if params.values.contains_key("blur") {
                params.float_or("blur", 0.0).max(0.0)
            } else {
                0.0
            };
            let blur_px =
                if blur_raw > 0.0 && blur_raw <= 1.0 && !params.values.contains_key("blurStrength")
                {
                    (blur_raw * 24.0).round().clamp(0.0, 64.0) as u32
                } else {
                    blur_raw.round().clamp(0.0, 64.0) as u32
                };
            let soften = if params.values.contains_key("soften") {
                params.float_or("soften", 0.08).clamp(0.0, 1.0)
            } else if blur_raw > 1.0 {
                (blur_raw / 60.0).clamp(0.0, 1.0)
            } else {
                blur_raw.clamp(0.0, 1.0)
            };
            let raw_thresh = params.float_or("threshold", 0.5);
            let norm_thresh = if raw_thresh > 1.0 {
                (raw_thresh / 100.0).clamp(0.0, 1.0)
            } else {
                raw_thresh.clamp(0.0, 1.0)
            };
            let grid_divs = if params.values.contains_key("gridDivisions") {
                params.float_or("gridDivisions", 12.0)
            } else {
                params.float_or("gridSize", 12.0)
            };
            let box_op = params.float_or("boxOpacity", 1.0);
            let marker_op = params.float_or("markerOpacity", 1.0);
            let line_op = params.float_or("lineOpacity", 0.9);
            let box_line_w = if params.values.contains_key("boxWidth") {
                params.float_or("boxWidth", 2.0)
            } else {
                params.float_or("boxLineWidth", 2.0)
            };
            let line_thick = if params.values.contains_key("lineWidth") {
                params.float_or("lineWidth", 2.0)
            } else {
                params.float_or("lineThickness", 2.0)
            };
            let has_fill_op_alias = params.values.contains_key("fillOpacity");
            let box_fill_op = if has_fill_op_alias {
                params.float_or("fillOpacity", 0.25).clamp(0.0, 1.0)
            } else {
                params.float_or("boxFillOpacity", 0.25).clamp(0.0, 1.0)
            };
            let box_fill_default = if has_fill_op_alias && box_fill_op > 1e-4 {
                1
            } else {
                0
            };
            let box_fill = params.int_or("boxFill", box_fill_default).clamp(0, 3) as f32;
            let spline_tension = params.float_or("splineTension", 0.0).clamp(-1.0, 1.0);
            let max_conn = params.int_or("maxConnections", 2).clamp(1, 4) as u32;
            let corner_style = params.int_or("cornerStyle", 0).clamp(0, 3) as u32;
            let min_size_px = params.float_or("minSize", 16.0).round().clamp(4.0, 512.0) as u32;
            let norm_pct = |v: f32| -> f32 {
                if v > 1.0 {
                    (v / 100.0).clamp(0.0, 1.0)
                } else {
                    v.clamp(0.0, 1.0)
                }
            };
            u.c0 = [key[0], key[1], key[2], spline_tension];
            u.c1 = [box_col[0], box_col[1], box_col[2], box_op];
            u.c2 = [marker_col[0], marker_col[1], marker_col[2], marker_op];
            u.c3 = [line_col[0], line_col[1], line_col[2], line_op];
            u.extra = (max_conn & 0xFF)
                | ((corner_style & 0xF) << 8)
                | ((min_size_px & 0xFFF) << 12)
                | ((blur_px & 0xFF) << 24);
            u.p0 = [
                norm_thresh,
                soften,
                grid_divs,
                params.float_or("opacity", 1.0),
            ];
            u.p1 = [
                box_line_w,
                params.float_or("markerSize", 10.0),
                params.float_or("markerRotation", 0.0).to_radians(),
                params.float_or("markerSides", 4.0),
            ];
            u.p2 = [
                line_thick,
                params.float_or("arrowSize", 10.0),
                params.float_or("arrowPosition", 0.5),
                params.int_or("boxShape", 0).clamp(0, 3) as f32,
            ];
            let p1_xy = params.vec2_or("point1Pos", [0.25, 0.35]);
            let p2_xy = params.vec2_or("point2Pos", [0.75, 0.35]);
            let p3_xy = params.vec2_or("point3Pos", [0.5, 0.7]);
            let p4_xy = params.vec2_or("point4Pos", [0.25, 0.75]);
            let p5_xy = params.vec2_or("point5Pos", [0.75, 0.75]);
            let p6_xy = params.vec2_or("point6Pos", [0.5, 0.25]);
            u.p3 = [
                norm_pct(params.float_or("point1X", p1_xy[0])),
                norm_pct(params.float_or("point1Y", p1_xy[1])),
                params.float_or("point1Size", 28.0),
                norm_pct(params.float_or("point2X", p2_xy[0])),
            ];
            u.p4 = [
                norm_pct(params.float_or("point2Y", p2_xy[1])),
                params.float_or("point2Size", 28.0),
                norm_pct(params.float_or("point3X", p3_xy[0])),
                norm_pct(params.float_or("point3Y", p3_xy[1])),
            ];
            let line_items = zc_project::effect_option_items("tracery", "lineType")
                .expect("Tracery line-type choice list");
            let line_type = match params.values.get("lineType") {
                Some(EffectParamValue::String(label)) => {
                    zc_project::effect_option_index(line_items, label, 0)
                }
                _ => params
                    .int_or("lineType", 0)
                    .clamp(0, line_items.len() as i32 - 1) as usize,
            };
            u.p5 = [
                params.float_or("point3Size", 28.0),
                params.float_or("dashLength", 8.0),
                params.float_or("dashGap", 6.0),
                line_type as f32,
            ];
            // `mode` is unused by Tracery. Pack the scalar connection-shape controls as
            // normalized bytes: spline continuity, spline bias, then the step-bend corner.
            let q_signed =
                |v: f32| -> u32 { (((v.clamp(-1.0, 1.0) + 1.0) * 0.5) * 255.0).round() as u32 };
            let q_unit = |v: f32| -> u32 { (v.clamp(0.0, 1.0) * 255.0).round() as u32 };
            u.mode = q_signed(params.float_or("splineContinuity", 0.0))
                | (q_signed(params.float_or("splineBias", 0.0)) << 8)
                | (q_unit(params.float_or("lineCorner", 0.5)) << 16);
            let lbl_dx = if params.values.contains_key("point1LabelDX") {
                params.float_or("point1LabelDX", 140.0)
            } else {
                params.float_or("labelOffsetX", 45.0)
            };
            let lbl_dy = if params.values.contains_key("point1LabelDY") {
                params.float_or("point1LabelDY", -80.0)
            } else {
                params.float_or("labelOffsetY", 35.0)
            };
            u.p6 = [
                params.int_or("markerShape", 0).clamp(0, 3) as f32,
                box_fill,
                lbl_dx,
                lbl_dy,
            ];
            // Pack manual points P4..P6 + gridMode / boxFillOpacity / arrowFilled in p7, m0, m1.
            u.p7 = [
                norm_pct(params.float_or("point4X", p4_xy[0])),
                norm_pct(params.float_or("point4Y", p4_xy[1])),
                params.float_or("point4Size", 28.0),
                norm_pct(params.float_or("point5X", p5_xy[0])),
            ];
            u.m0 = [
                norm_pct(params.float_or("point5Y", p5_xy[1])),
                params.float_or("point5Size", 28.0),
                norm_pct(params.float_or("point6X", p6_xy[0])),
                norm_pct(params.float_or("point6Y", p6_xy[1])),
            ];
            u.m1 = [
                params.float_or("point6Size", 28.0),
                box_fill_op,
                params.float_or("gridOpacity", 0.35).clamp(0.0, 1.0),
                params.int_or("gridMode", 0).clamp(0, 1) as f32,
            ];
            let show_mask = u32::from(params.bool_or("showMask", false));
            let grid_on =
                u32::from(params.bool_or("gridEnable", params.bool_or("showGrid", false)));
            let box_on = u32::from(if params.values.contains_key("showBoxes") {
                params.bool_or("showBoxes", true)
            } else {
                params.bool_or("boxEnable", true)
            });
            let lines_on = u32::from(if params.values.contains_key("showLines") {
                params.bool_or("showLines", true)
            } else {
                params.bool_or("linesEnable", true)
            });
            let arrow_on = u32::from(params.bool_or("arrowEnable", false));
            let labels_on = u32::from(params.bool_or("labelsEnable", false));
            let marker_filled = u32::from(params.bool_or("markerFilled", true));
            let detect_on = u32::from(params.bool_or("detectEnable", true));
            let dash_on = u32::from(params.bool_or("dashEnable", false));
            let pt1_on = u32::from(params.bool_or("point1Enable", false));
            let pt2_on = u32::from(params.bool_or("point2Enable", false));
            let pt3_on = u32::from(params.bool_or("point3Enable", false));
            let pt4_on = u32::from(params.bool_or("point4Enable", false));
            let pt5_on = u32::from(params.bool_or("point5Enable", false));
            let pt6_on = u32::from(params.bool_or("point6Enable", false));
            u.flags = show_mask
                | (grid_on << 1)
                | (box_on << 2)
                | (lines_on << 3)
                | (arrow_on << 4)
                | (labels_on << 5)
                | (marker_filled << 6)
                | (detect_on << 7)
                | (dash_on << 8)
                | (pt1_on << 9)
                | (pt2_on << 10)
                | (pt3_on << 11)
                | (pt4_on << 12)
                | (pt5_on << 13)
                | (pt6_on << 14);
        }
        "ascii" => {
            let cell = if params.values.contains_key("blockSize") {
                let b = params.float_or("blockSize", 23.0).max(4.0);
                // Square `blockSize × blockSize` grid cells.
                [b, b]
            } else {
                params.vec2_or("cellSize", [8.0, 12.0])
            };
            let default_mode = if params.values.contains_key("blockSize") {
                0
            } else {
                1
            };
            let color_mode = params.int_or("colorMode", default_mode).clamp(0, 4) as u32;
            let fg = match color_mode {
                2 => params.vec3_or("duotoneLight", params.vec3_or("fgColor", [1.0, 1.0, 1.0])),
                3 => params.vec3_or("monoColor", params.vec3_or("fgColor", [0.2, 1.0, 0.4])),
                _ => params.vec3_or("whiteColor", params.vec3_or("fgColor", [1.0, 1.0, 1.0])),
            };
            let bg = match color_mode {
                2 => params.vec3_or("duotoneDark", params.vec3_or("bgColor", [0.05, 0.05, 0.1])),
                _ => {
                    if params.values.contains_key("background") {
                        params.vec3_or("background", [0.03, 0.03, 0.04])
                    } else if params.values.contains_key("backgroundColor") {
                        params.vec3_or("backgroundColor", [0.03, 0.03, 0.04])
                    } else {
                        params.vec3_or("bgColor", [0.0, 0.0, 0.0])
                    }
                }
            };
            let black_col = params.vec3_or("blackColor", [0.15, 0.15, 0.18]);
            let grey_col = params.vec3_or("greyColor", [0.6, 0.6, 0.65]);
            let charset_items = zc_project::effect_option_items("ascii", "charset")
                .expect("ASCII charset choice list");
            let mut charset = match params.values.get("charset") {
                Some(EffectParamValue::String(s)) => {
                    let canonical = zc_project::effect_option_index(charset_items, s, usize::MAX);
                    if canonical != usize::MAX {
                        canonical
                    } else {
                        // ZoidCraft once exposed renderer-internal Dense/Binary/Symbols names.
                        match s.trim().to_ascii_lowercase().as_str() {
                            "dense" => 2,
                            "shade" => 1,
                            "binary" => 3,
                            "katakana" | "symbols" => 2,
                            _ => 0,
                        }
                    }
                }
                _ => {
                    let raw = params.int_or("charset", 0);
                    if raw == 5 {
                        // Pre-parity ZoidCraft builds used 5 for custom. Canonical Zoidium uses 4.
                        charset_items.len() - 1
                    } else {
                        raw.clamp(0, charset_items.len() as i32 - 1) as usize
                    }
                }
            } as f32;
            let custom_chars = params.string("customChars").unwrap_or("");
            let has_non_default_custom = !custom_chars.is_empty() && custom_chars != "@%#*+=-:. ";
            if has_non_default_custom && !params.values.contains_key("charset") {
                charset = 4.0;
            }
            let font_items = zc_project::effect_option_items("ascii", "fontFamily")
                .expect("ASCII font choice list");
            let font_family = match params.values.get("fontFamily") {
                Some(EffectParamValue::String(s)) => {
                    let canonical = zc_project::effect_option_index(font_items, s, usize::MAX);
                    if canonical != usize::MAX {
                        canonical
                    } else {
                        // Legacy renderer style names map to their closest canonical family.
                        match s.trim().to_ascii_lowercase().as_str() {
                            "bold" | "thick" => 1,
                            "block" | "pixel" => 2,
                            "retro" | "thin" | "crt" => 3,
                            _ => 0,
                        }
                    }
                }
                _ => params
                    .int_or("fontFamily", 0)
                    .clamp(0, font_items.len() as i32 - 1) as usize,
            } as f32;
            let rand_scale_raw = params.float_or("randomScale", 0.0);
            let rand_scale = if rand_scale_raw > 1.5 {
                rand_scale_raw / 100.0
            } else {
                rand_scale_raw
            };
            let sine_freq = if params.values.contains_key("sineFrequency") {
                params.float_or("sineFrequency", 0.1)
            } else {
                params.float_or("sineFreq", 1.5)
            };
            let sine_int_raw = params.float_or("sineIntensity", 1.0);
            let sine_int = if sine_int_raw > 1.5 {
                sine_int_raw / 100.0
            } else {
                sine_int_raw
            };
            let norm_op = |key: &str, def: f32| -> f32 {
                let raw = params.float_or(key, def);
                if raw > 1.0 {
                    (raw / 100.0).clamp(0.0, 1.0)
                } else {
                    raw.clamp(0.0, 1.0)
                }
            };
            let master_op = norm_op("opacity", 1.0);
            let bg_op = if params.values.contains_key("backgroundOpacity") {
                norm_op("backgroundOpacity", 1.0)
            } else {
                norm_op("bgOpacity", 1.0)
            };
            u.mode = color_mode;
            u.p0 = [
                (cell[0] * res_scale[0]).max(2.0),
                (cell[1] * res_scale[1]).max(2.0),
                params.float_or("brightness", 0.0),
                params.float_or("contrast", 1.0),
            ];
            u.p1 = [
                charset,
                font_family,
                rand_scale,
                params.float_or("noiseIntensity", 0.0),
            ];
            u.p2 = [
                params.float_or("sineSpeed", 1.0),
                sine_freq,
                params.float_or("sineSize", 16.0) * res_scale[1],
                sine_int,
            ];
            u.p3 = [
                params.float_or("noiseScale", 1.0),
                params.float_or("noiseSpeed", 1.0),
                params.float_or("noiseOctaves", 3.0),
                params.float_or("noisePersistence", 0.5),
            ];
            u.p4 = [
                params.float_or("scrollWaves", 2.0),
                params.float_or("scrollSpeed", 1.0),
                params.float_or("glitchAmount", 12.0) * res_scale[0],
                params.float_or("glitchSpeed", 1.0),
            ];
            u.p5 = [
                norm_op("blackOpacity", 1.0),
                norm_op("whiteOpacity", 1.0),
                norm_op("greyOpacity", 1.0),
                norm_op("alphaOpacity", 0.0),
            ];
            u.extra = params.float_or("charSize", 18.0).round().clamp(1.0, 255.0) as u32;
            if charset >= 3.5 {
                let ramp = if custom_chars.is_empty() {
                    "@%#*+=-:. "
                } else {
                    custom_chars
                };
                let (p6, p7, m0, m1) = pack_ascii_custom_ramp_lut(ramp);
                u.p6 = p6;
                u.p7 = p7;
                u.m0 = m0;
                u.m1 = m1;
            } else if charset < 0.5 {
                let (p6, p7, m0, m1) = pack_ascii_standard_band_lut(params);
                u.p6 = p6;
                u.p7 = p7;
                u.m0 = m0;
                u.m1 = m1;
            }
            u.c0 = [fg[0], fg[1], fg[2], master_op];
            u.c1 = [bg[0], bg[1], bg[2], bg_op];
            u.c2 = [black_col[0], black_col[1], black_col[2], 1.0];
            u.c3 = [grey_col[0], grey_col[1], grey_col[2], 1.0];
            let rand_chars = u32::from(if params.values.contains_key("randomCharacters") {
                params.bool_or("randomCharacters", false)
            } else {
                params.bool_or("randomChars", false)
            });
            let sine_on = u32::from(params.bool_or("sineEnable", false));
            let sine_rad = u32::from(params.bool_or("sineRadial", false));
            let noise_on = u32::from(params.bool_or("noiseEnable", false));
            let noise_turb = u32::from(if params.values.contains_key("noiseType") {
                params.int_or("noiseType", 0) >= 3
            } else {
                params.bool_or("noiseTurbulent", false)
            });
            let scroll_on = u32::from(params.bool_or("scrollEnable", false));
            let glitch_on = u32::from(params.bool_or("glitchEnable", false));
            let invert_on = u32::from(params.bool_or("invert", false));
            u.flags = rand_chars
                | (sine_on << 1)
                | (sine_rad << 2)
                | (noise_on << 3)
                | (noise_turb << 4)
                | (scroll_on << 5)
                | (glitch_on << 6)
                | (invert_on << 8);
        }
        "magiclooks" => {
            let sh = params.vec3_or("shadowTint", [1.0, 1.0, 1.0]);
            let hi = params.vec3_or("highlightTint", [1.0, 1.0, 1.0]);
            u.p0 = [
                params.float_or("exposure", 0.0),
                params.float_or("contrast", 1.0),
                params.float_or("saturation", 1.0),
                params.float_or("diffusion", 0.0),
            ];
            u.p1 = [
                params.float_or("temperature", 0.0),
                params.float_or("tint", 0.0),
                params.float_or("splitBalance", 0.5),
                params.float_or("strength", 1.0),
            ];
            u.p2 = [
                params.float_or("vignetteStrength", 0.0),
                params.float_or("vignetteRadius", 0.75),
                params.float_or("chromaticAberration", 0.0),
                params.float_or("grain", 0.0),
            ];
            u.c0 = [sh[0], sh[1], sh[2], 1.0];
            u.c1 = [hi[0], hi[1], hi[2], 1.0];
        }
        "smartmotionblur" => {
            let amt = if params.values.contains_key("amount") {
                params.float_or("amount", 0.5)
            } else if params.values.contains_key("blurAmount") {
                params.float_or("blurAmount", 0.5)
            } else {
                params.float_or("strength", 0.5)
            };
            let sens = if params.values.contains_key("sensitivity") {
                params.float_or("sensitivity", 70.0)
            } else {
                params.float_or("motionSensitivity", 70.0)
            };
            let is_lite_sens = effect_id == "smart-motion-blur-lite"
                || params.values.contains_key("qualityPresetVersion")
                || params.values.contains_key("trackFrame");
            let sens01 = if is_lite_sens && sens <= 1.0 {
                sens.clamp(0.0, 1.0)
            } else {
                (sens / 100.0).clamp(0.0, 1.0)
            };
            let smooth = if params.values.contains_key("smoothness") {
                params.float_or("smoothness", 50.0)
            } else {
                params.float_or("vectorSmoothness", 50.0)
            };
            let taps = if let Some(q_str) = params.string("quality") {
                match q_str.trim().to_ascii_lowercase().as_str() {
                    "full" | "high" | "ultra" => 24u32,
                    "1/2" | "half" | "medium" | "med" => 16u32,
                    "1/4" | "quarter" => 12u32,
                    "1/8" | "eighth" | "low" => 8u32,
                    _ => 16u32,
                }
            } else if is_lite_sens {
                // Zoidium `smart-motion-blur-lite`: 0=Full, 1=1/2, 2=1/4, 3=1/8 (0 is highest quality)
                match params.int_or("quality", 1).clamp(0, 3) {
                    0 => 24u32,
                    1 => 16u32,
                    2 => 12u32,
                    _ => 8u32,
                }
            } else {
                match params.int_or("quality", 1).clamp(0, 2) {
                    0 => 8u32,
                    2 => 24u32,
                    _ => 16u32,
                }
            };
            let shutter_angle = params.float_or("shutterAngle", 180.0).clamp(0.0, 720.0);
            let shutter_phase = params.float_or("shutterPhase", -90.0).clamp(-360.0, 360.0);
            let shutter_span = (shutter_angle / 180.0).max(0.0);
            let shutter_start = shutter_phase / 180.0;

            let quality_level = if is_lite_sens {
                if let Some(EffectParamValue::String(label)) = params.values.get("quality") {
                    zc_project::effect_option_index(
                        zc_project::ZSMB_QUALITY_ITEMS.as_slice(),
                        label,
                        1,
                    ) as u32
                } else {
                    params.int_or("quality", 1).clamp(0, 3) as u32
                }
            } else {
                0
            };
            let analysis_divisor = if is_lite_sens {
                [1.0_f32, 8.0, 16.0, 32.0][quality_level as usize]
            } else {
                1.0
            };

            u.mode = params.int_or("view", 0).clamp(0, 2) as u32;
            u.extra = taps;
            u.flags = u32::from(has_aux) | (u32::from(has_aux2) << 1);
            u.p0 = [
                amt,
                sens01,
                params.float_or("maxDisplacement", 256.0).clamp(1.0, 256.0),
                (smooth / 100.0).clamp(0.0, 1.0),
            ];
            u.p1 = [
                shutter_start,
                shutter_span,
                quality_level as f32,
                analysis_divisor,
            ];
        }
        "echo" => {
            let is_legacy = effect_id == "echo-legacy"
                || params.bool_or("legacyMode", false)
                || (params.values.contains_key("strength")
                    && !params.values.contains_key("composite")
                    && !params.values.contains_key("operator"));
            if is_legacy {
                let weight = params.float_or("weight", params.float_or("startingIntensity", 1.0));
                let decay = params.float_or("decay", 0.5);
                let strength = params.float_or("strength", 1.0);
                let threshold = params.float_or("threshold", 0.0);
                let wsum = params.float_or("wsum", 1.0);
                let finalize = if params.bool_or("finalize", false) {
                    1.0
                } else {
                    0.0
                };
                u.mode = params.int_or("mode", 0).clamp(0, 3) as u32;
                u.flags = u32::from(has_aux) | (1u32 << 1);
                u.p0 = [weight, decay, strength, threshold];
                u.p1 = [wsum, finalize, 0.0, 0.0];
            } else {
                let weight = if params.values.contains_key("startingIntensity") {
                    params.float_or("startingIntensity", 1.0)
                } else if params.values.contains_key("opacity") {
                    params.float_or("opacity", 0.75)
                } else {
                    params.float_or("weight", 1.0)
                };
                let mode = if params.values.contains_key("composite") {
                    // Zoidium native-fx echo.js: 0=over, 1=behind, 2=add, 3=screen, 4=maximum
                    match params.int_or("composite", 0) {
                        0 => 4,
                        1 => 5,
                        2 => 0,
                        3 => 3,
                        _ => 1,
                    }
                } else {
                    params.int_or("operator", 0).clamp(0, 6) as u32
                };
                let newest_on_top = u32::from(
                    params.bool_or("newestOnTop", params.bool_or("compositeInFront", false)),
                );
                u.mode = mode;
                u.flags = u32::from(has_aux) | (newest_on_top << 2);
                u.p0 = [weight, params.float_or("decay", 0.5), 1.0, 0.0];
            }
        }
        // 16 Zoidium nativeEffects + helpers
        "timedisplacement" => {
            let max_disp = if params.values.contains_key("maxTime") {
                params.float_or("maxTime", 1.0)
            } else {
                params.float_or("maxDisplacement", 1.0)
            };
            let time_res = if params.values.contains_key("resolution") {
                params.int_or("resolution", 16)
            } else {
                params.int_or("timeResolution", 30)
            }
            .clamp(2, 120) as f32;
            let stretch = u32::from(params.bool_or("stretchMap", true)) as f32;
            let map_scale = params.vec2_or("mapScale", [1.0, 1.0]);
            let map_off = params.vec2_or("mapOffset", [0.0, 0.0]);
            let has_slice_idx = params.values.contains_key("sliceIndex");
            u.mode = if has_slice_idx { 0 } else { 1 };
            u.flags = u32::from(has_aux) | (u32::from(has_aux2) << 1);
            u.p0 = [
                params.float_or("sliceIndex", 0.0),
                params.float_or("numSlices", time_res),
                map_scale[0],
                map_scale[1],
            ];
            u.p1 = [map_off[0], map_off[1], max_disp, stretch];
        }
        "ccwidetime" => {
            let fwd = params.int_or("forwardSteps", 2).clamp(0, 64) as f32;
            let bwd = params.int_or("backwardSteps", 2).clamp(0, 64) as f32;
            let default_w = 1.0 / (1.0 + fwd + bwd).max(1.0);
            let wt = params.float_or("weight", default_w);
            let is_init = u32::from(params.bool_or("init", false));
            let is_accum = u32::from(params.bool_or("nativeMotionBlur", false));
            u.flags = u32::from(has_aux) | (is_init << 1) | (is_accum << 2);
            u.p0 = [wt, fwd, bwd, 0.0];
        }
        "timedifference" => {
            let contrast = params.float_or("contrast", 0.0);
            let gain = (1.0 + contrast / 25.0).max(0.0);
            let offset = params.float_or("offset", 0.04);
            let abs_diff = u32::from(params.bool_or("absoluteDifference", true));
            u.mode = params.int_or("alphaChannel", 0).clamp(0, 8) as u32;
            u.flags = u32::from(has_aux) | (abs_diff << 1);
            u.p0 = [gain, offset, contrast, 0.0];
        }
        "colordiffkey" => {
            let key_raw = params.vec3_or("keyColor", [0.0, 1.0, 0.0]);
            let accurate = if params.values.contains_key("colorMatchingAccuracy") {
                params.int_or("colorMatchingAccuracy", 0) != 0
            } else {
                params.int_or("matchingMethod", 0) != 0
            };
            let kc = if accurate {
                [
                    srgb_to_linear_cpu(key_raw[0]),
                    srgb_to_linear_cpu(key_raw[1]),
                    srgb_to_linear_cpu(key_raw[2]),
                ]
            } else {
                key_raw
            };
            let (pri, o1, o2) = dominant_channel_triple(kc);
            let diff1 = (kc[pri] - kc[o1]).max(0.05);
            let diff2 = (kc[pri] - kc[o2]).max(0.05);
            u.mode = params.int_or("view", 0).clamp(0, 5) as u32;
            u.c0 = [key_raw[0], key_raw[1], key_raw[2], 1.0];
            u.p0 = [
                pri as f32,
                o1 as f32,
                o2 as f32,
                f32::from(u8::from(accurate)),
            ];
            u.p1 = [
                diff1,
                diff2,
                params.float_or("partialAGamma", 1.0),
                params.float_or("partialBGamma", 1.0),
            ];
            u.p2 = [
                params.float_or("partialAInBlack", 0.0),
                params.float_or("partialAInWhite", 255.0),
                params.float_or("partialAOutBlack", 0.0),
                params.float_or("partialAOutWhite", 255.0),
            ];
            u.p3 = [
                params.float_or("partialBInBlack", 0.0),
                params.float_or("partialBInWhite", 255.0),
                params.float_or("partialBOutBlack", 0.0),
                params.float_or("partialBOutWhite", 255.0),
            ];
            let matte_black = if params.values.contains_key("blackLevel") {
                params.float_or("blackLevel", 0.0)
            } else {
                params.float_or("matteInBlack", 0.0)
            };
            let matte_white = if params.values.contains_key("whiteLevel") {
                params.float_or("whiteLevel", 255.0)
            } else {
                params.float_or("matteInWhite", 255.0)
            };
            let matte_gamma = if params.values.contains_key("gamma") {
                params.float_or("gamma", 1.0)
            } else {
                params.float_or("matteGamma", 1.0)
            };
            u.p4 = [
                matte_black,
                matte_white,
                matte_gamma,
                params.float_or("matchingSoftness", 0.0) / 100.0,
            ];
        }
        "advspill" => {
            let key = params.vec3_or("keyColor", [0.0, 1.0, 0.0]);
            let (pri, o1, o2) = dominant_channel_triple(key);
            let key_hue = rgb_hue_cpu(key);
            let method = params.int_or("method", 0);
            let suppression = (params.float_or("suppression", 100.0) / 100.0).clamp(0.0, 2.0);
            let (tolerance, spill_range, luma_corr, desat, neutral) = if method == 0 {
                // Zoidium `advspill.js:158-170`: Standard mode fixes tolerance=1 and zeroes Ultra params.
                (1.0, 0.0, 0.0, 0.0, 0.0)
            } else {
                let tol = (params.float_or("tolerance", 50.0) / 100.0).clamp(0.0, 1.0);
                let sr = (params.float_or("spillRange", 50.0) / 100.0).clamp(0.0, 1.0);
                let lc = if params.values.contains_key("preserveLuminance") {
                    if params.bool_or("preserveLuminance", true) {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    (params.float_or("lumaCorrection", 0.0) / 100.0).clamp(0.0, 2.0)
                };
                let ds = (params.float_or("desaturate", 0.0) / 100.0).clamp(0.0, 1.0);
                let nt = if params.values.contains_key("spillColorCorrection") {
                    (params.float_or("spillColorCorrection", 0.0) / 100.0).clamp(0.0, 1.0)
                } else {
                    (params.float_or("neutral", 0.0) / 100.0).clamp(0.0, 1.0)
                };
                (tol, sr, lc, ds, nt)
            };
            u.p0 = [pri as f32, o1 as f32, o2 as f32, key_hue];
            u.p1 = [suppression, spill_range, luma_corr, tolerance];
            u.p2 = [desat, neutral, 0.0, 0.0];
        }
        "keycleaner" => {
            let rad = params
                .float_or("additionalEdgeRadius", 10.0)
                .clamp(0.0, 100.0);
            let chatter = f32::from(u8::from(params.bool_or("reduceChatter", false)));
            // Zoidium `keycleaner.js:48-74`: `alphaContrast` is `100..500` (100 = neutral 1.0).
            let contrast = if params.values.contains_key("alphaContrast") {
                (params.float_or("alphaContrast", 100.0) / 100.0).clamp(0.25, 5.0)
            } else {
                let raw = params.float_or("alphaContrastStrength", 0.0);
                1.0 + (raw / 100.0).clamp(0.0, 1.0) * 4.0
            };
            let recover_raw = if params.values.contains_key("strength") {
                params.float_or("strength", 100.0)
            } else {
                params.float_or("recoverDetails", 50.0)
            };
            let recover = (recover_raw / 100.0).clamp(0.0, 1.0);
            let est_sigma = (rad * 0.5).max(0.0);
            let est_step = (est_sigma * 0.75).clamp(1.0, 4.0);
            u.p0 = [chatter, contrast, recover, est_sigma];
            u.p1 = [est_step, rad.clamp(0.0, 24.0), 0.0, 0.0];
        }
        "linearcolorkey" => {
            let key = params.vec3_or("keyColor", [0.0, 0.0, 1.0]);
            let tol_raw = if params.values.contains_key("tolerance") {
                params.float_or("tolerance", 10.0)
            } else {
                params.float_or("matchingTolerance", 10.0)
            };
            let soft_raw = if params.values.contains_key("softness") {
                params.float_or("softness", 10.0)
            } else {
                params.float_or("matchingSoftness", 10.0)
            };
            let tol = (tol_raw / 100.0).clamp(0.0, 1.0);
            let soft = (soft_raw / 100.0).clamp(0.0, 1.0);
            let keep = f32::from(u8::from(params.int_or("keyOperation", 0) != 0));
            let match_mode = if params.values.contains_key("matchColors") {
                params.int_or("matchColors", 0)
            } else {
                params.int_or("matchingColors", 0)
            }
            .clamp(0, 2) as f32;
            u.mode = params.int_or("view", 0).clamp(0, 2) as u32;
            u.c0 = [key[0], key[1], key[2], 1.0];
            u.p0 = [match_mode, tol, soft, keep];
        }
        "radiowaves" => {
            let prod = params.vec2_or("producerPoint", [0.5, 0.5]);
            let col = params.vec4_or("color", [1.0, 1.0, 1.0, 1.0]);
            let wave_type = params.int_or("waveType", 0);
            let sides_raw = if params.values.contains_key("polygonSides") {
                params.int_or("polygonSides", 0)
            } else {
                params.int_or("sides", 0)
            };
            let is_star = params.bool_or("star", false);
            // Zoidium `radiowaves.js`: `waveType == 1` (Circle) or `sides >= 64` without star -> smooth circle (`0.0`).
            let sides = if wave_type == 1 || (!is_star && sides_raw >= 64) {
                0
            } else {
                sides_raw.clamp(0, 64)
            };
            let sides_f = if sides >= 3 { sides as f32 } else { 0.0 };
            let star_k = if is_star && sides >= 3 {
                if params.values.contains_key("starInnerRadius") {
                    params.float_or("starInnerRadius", 0.5).clamp(0.05, 0.99)
                } else {
                    (1.0 + params.float_or("starDepth", -0.3)).clamp(0.05, 0.99)
                }
            } else {
                0.0
            };
            let t_sec = if params.values.contains_key("time") {
                params.float_or("time", params.time)
            } else {
                params.time
            };
            let comp_orig = u32::from(if params.values.contains_key("composite") {
                params.bool_or("composite", true)
            } else {
                params.bool_or("compositeOriginal", true)
            });
            let do_reflect = u32::from(params.bool_or("reflection", false));
            let op_raw = params.float_or("opacity", 1.0);
            let op01 = if op_raw > 1.0 {
                (op_raw / 100.0).clamp(0.0, 1.0)
            } else {
                op_raw.clamp(0.0, 1.0)
            };
            u.flags = comp_orig | (do_reflect << 1);
            u.c0 = col;
            u.p0 = [
                prod[0],
                prod[1],
                params.float_or("frequency", 1.0).max(0.01),
                params.float_or("expansion", 100.0),
            ];
            u.p1 = [
                params.float_or("orientation", 0.0).to_radians(),
                params.float_or("direction", 0.0).to_radians(),
                params.float_or("velocity", 0.0),
                params.float_or("spin", 0.0).to_radians(),
            ];
            u.p2 = [
                params.float_or("lifespan", 3.0).max(0.01),
                params.float_or("startWidth", 6.0),
                params.float_or("endWidth", 2.0),
                params.float_or("fadeIn", 0.2),
            ];
            u.p3 = [params.float_or("fadeOut", 0.5), op01, sides_f, star_k];
            u.p4 = [
                t_sec,
                params.int_or("profile", 0).clamp(0, 6) as f32,
                0.0,
                0.0,
            ];
        }
        "beam" => {
            let sp = params.vec2_or("startPoint", [0.25, 0.5]);
            let ep = params.vec2_or("endPoint", [0.75, 0.5]);
            let len_raw = params.float_or("length", 50.0);
            let len01 = if len_raw > 1.0 {
                (len_raw / 100.0).clamp(0.0, 1.0)
            } else {
                len_raw.clamp(0.0, 1.0)
            };
            let time_raw = params.float_or("time", 50.0);
            let time_is_secs = params.bool_or("_timeIsSeconds", false);
            let time01 = if time_is_secs {
                // Default `expr = "time"` supplies playback seconds: loop smoothly across visible travel!
                (time_raw * 0.35 + 0.15).rem_euclid(1.0)
            } else if time_raw > 1.0 {
                (time_raw / 100.0).clamp(0.0, 1.0)
            } else {
                time_raw.clamp(0.0, 1.0)
            };
            let soft_raw = params.float_or("softness", 50.0);
            let soft01 = if soft_raw > 1.0 {
                (soft_raw / 100.0).clamp(0.0, 1.0)
            } else {
                soft_raw.clamp(0.0, 1.0)
            };
            let t0 = (time01 * (1.0 - len01)).clamp(0.0, 1.0);
            let t1 = (t0 + len01).clamp(0.0, 1.0);
            let in_col = params.vec3_or("insideColor", [1.0, 1.0, 1.0]);
            let out_col = params.vec3_or("outsideColor", [1.0, 0.15, 0.15]);
            let comp_orig = u32::from(if params.values.contains_key("composite") {
                params.bool_or("composite", true)
            } else {
                params.bool_or("compositeOriginal", true)
            });
            let persp = u32::from(params.bool_or("perspective", true));
            u.flags = comp_orig | (persp << 1);
            u.c0 = [in_col[0], in_col[1], in_col[2], 1.0];
            u.c1 = [out_col[0], out_col[1], out_col[2], 1.0];
            u.p0 = [sp[0], sp[1], ep[0], ep[1]];
            u.p1 = [t0, t1, len01, soft01];
            u.p2 = [
                params.float_or("startThickness", 10.0),
                params.float_or("endThickness", 10.0),
                0.0,
                0.0,
            ];
        }
        "ccpageturn" => {
            let fp = params.vec2_or("foldPosition", [0.7, 0.7]);
            let paper = params.vec3_or("paperColor", [1.0, 1.0, 1.0]);
            let back_op_raw = if params.values.contains_key("backPageOpacity") {
                params.float_or("backPageOpacity", 75.0)
            } else {
                params.float_or("backOpacity", 75.0)
            };
            let back_op = if back_op_raw > 1.0 {
                (back_op_raw / 100.0).clamp(0.0, 1.0)
            } else {
                back_op_raw.clamp(0.0, 1.0)
            };
            let back_src = if params.values.contains_key("backSource") {
                params.int_or("backSource", 0)
            } else {
                params.int_or("backPage", 0)
            };
            u.mode = params.int_or("render", 0).clamp(0, 2) as u32;
            u.c0 = [paper[0], paper[1], paper[2], 1.0];
            u.p0 = [
                fp[0],
                fp[1],
                params.float_or("foldDirection", 315.0),
                params.float_or("foldRadius", 20.0),
            ];
            u.p1 = [
                params.float_or("lightDirection", -45.0),
                back_op,
                back_src.clamp(0, 1) as f32,
                0.0,
            ];
        }
        "cardwipe" => {
            let comp_raw = if params.values.contains_key("completion") {
                params.float_or("completion", 0.0)
            } else if params.values.contains_key("transitionCompletion") {
                params.float_or("transitionCompletion", 0.0)
            } else {
                0.0
            };
            let comp01 = (comp_raw / 100.0).clamp(0.0, 1.0);
            let tw_raw = params.float_or("transitionWidth", 50.0);
            let tw01 = (tw_raw / 100.0).clamp(0.01, 1.0);
            let back_col = params.vec3_or("backColor", [0.2, 0.2, 0.25]);
            let seed = if params.values.contains_key("randomSeed") {
                params.int_or("randomSeed", 1)
            } else {
                params.int_or("seed", 1)
            }
            .unsigned_abs()
            .max(1);
            let tr_raw = params.float_or("timingRandomness", 0.0);
            let tr01 = if tr_raw > 1.0 {
                (tr_raw / 100.0).clamp(0.0, 1.0)
            } else {
                tr_raw.clamp(0.0, 1.0)
            };
            u.mode = params.int_or("backLayer", 0).clamp(0, 1) as u32;
            u.extra = seed;
            u.c0 = [back_col[0], back_col[1], back_col[2], 1.0];
            u.p0 = [
                params.int_or("rows", 8).clamp(1, 200) as f32,
                params.int_or("columns", 8).clamp(1, 200) as f32,
                params.float_or("cardScale", 1.0).clamp(0.05, 10.0),
                comp01,
            ];
            u.p1 = [
                tw01,
                params.int_or("flipAxis", 0).clamp(0, 2) as f32,
                params.int_or("flipDirection", 0).clamp(0, 2) as f32,
                params.int_or("flipOrder", 0).clamp(0, 8) as f32,
            ];
            u.p2 = [
                tr01,
                params.float_or("cameraDistance", 2.5).max(1.0),
                params.float_or("lightIntensity", 1.0).max(0.0),
                params.float_or("ambientLight", 0.25).clamp(0.0, 2.0),
            ];
        }
        "ccpixelpolly" => {
            let t = if params.values.contains_key("time") {
                params.float_or("time", 0.0) - params.float_or("startTime", 0.0)
            } else {
                params.time - params.float_or("startTime", 0.0)
            };
            let fc = params.vec2_or("forceCenter", [0.5, 0.5]);
            let obj_mode = params.int_or("object", 1).clamp(0, 3);
            let flat_mode = if params.values.contains_key("object") {
                obj_mode == 0 || obj_mode == 2
            } else {
                params.int_or("texture", 0) != 0
            };
            let seed = if params.values.contains_key("randomSeed") {
                params.float_or("randomSeed", 1.0)
            } else {
                params.float_or("seed", 1.0)
            };
            u.flags = u32::from(flat_mode);
            u.p0 = [
                t.max(0.0),
                params.float_or("gridSpacing", 10.0).clamp(1.0, 500.0),
                params.float_or("force", 100.0),
                params.float_or("gravity", 1.0),
            ];
            u.p1 = [fc[0], fc[1], params.float_or("spinning", 0.0), seed];
        }
        "radialshadow" => {
            let ls = params.vec2_or("lightSource", [0.3, 0.3]);
            let col = if params.values.contains_key("color") {
                params.vec3_or("color", [0.0, 0.0, 0.0])
            } else {
                params.vec3_or("shadowColor", [0.0, 0.0, 0.0])
            };
            let op_raw = params.float_or("opacity", 75.0);
            let op01 = if op_raw > 1.0 {
                (op_raw / 100.0).clamp(0.0, 1.0)
            } else {
                op_raw.clamp(0.0, 1.0)
            };
            let ci_raw = params.float_or("colorInfluence", 0.0);
            let ci01 = if ci_raw > 1.0 {
                (ci_raw / 100.0).clamp(0.0, 1.0)
            } else {
                ci_raw.clamp(0.0, 1.0)
            };
            u.mode = params.int_or("render", 0).clamp(0, 1) as u32;
            u.flags = u32::from(params.bool_or("shadowOnly", false));
            u.c0 = [col[0], col[1], col[2], 1.0];
            u.p0 = [
                ls[0],
                ls[1],
                params.float_or("projectionDistance", 50.0),
                params.float_or("softness", 12.0).max(0.0),
            ];
            u.p1 = [op01, ci01, 0.0, 0.0];
        }
        "layerinputdisplacement" => {
            let doff = params.vec2_or("displacementOffset", [0.0, 0.0]);
            let off = params.vec2_or("offset", [0.0, 0.0]);
            let sc = params.vec2_or("scale", [1.0, 1.0]);
            let rot = params.float_or("rotation", 0.0);
            let ud = params.vec3_or("uDisplacement", [1.0, 0.0, 0.0]);
            let vd = params.vec3_or("vDisplacement", [1.0, 0.0, 0.0]);
            let (m0, m1) = compute_overlay_uv_transform(off, sc, rot, u.resolution);
            u.mode = params.int_or("wrap", 2).clamp(0, 2) as u32;
            u.flags = u32::from(has_aux);
            u.p0 = [doff[0], doff[1], params.float_or("amount", 0.1), rot];
            u.p1 = [off[0], off[1], sc[0], sc[1]];
            u.p2 = [ud[0], ud[1], ud[2], 0.0];
            u.p3 = [vd[0], vd[1], vd[2], 0.0];
            u.m0 = m0;
            u.m1 = m1;
        }
        "framemix" => {
            let frac = if params.values.contains_key("frac") {
                params.float_or("frac", 0.5)
            } else {
                params.float_or("mix", 0.5)
            };
            u.mode = params
                .int_or("blendMode", params.int_or("mode", 0))
                .clamp(0, 2) as u32;
            u.flags = u32::from(has_aux);
            u.p0 = [frac.clamp(0.0, 1.0), 0.0, 0.0, 0.0];
        }
        "shutteraccum" => {
            let wt = params.float_or("weight", 1.0);
            let inv_total = params.float_or("invTotalWeight", 1.0);
            let is_init = u32::from(params.bool_or("init", false));
            let is_final = u32::from(params.bool_or("finalize", false));
            u.flags = u32::from(has_aux) | (is_init << 1) | (is_final << 2);
            u.p0 = [wt, inv_total, 0.0, 0.0];
        }
        _ => {}
    }
    u
}
