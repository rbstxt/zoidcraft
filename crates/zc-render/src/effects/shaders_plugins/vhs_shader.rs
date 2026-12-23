/// VHS (`vhs`, OpenZoid Legacy).
/// Full Zoidium `plugins/openzoid-legacy/effects/vhs-shaders.js` signal pipeline:
/// per-line jitter, flagwave skew, global jitter X/Y, vertical roll + seam, slice tears,
/// fast-forward sine skew + noise bars, tracking displaced band + head-switching,
/// staticWarp / anisotropyWarp bands, diagonal crease, evolving streak noise,
/// chroma-under bleed + blotches, VHS asymmetric sharpen, signalStrength hue tears,
/// colorStripes, chromaCrawl comb-filter failure, chromaLoss, dropout streaks,
/// snowDots / speedDots / anisoSnow, ghost, flicker AGC/flashes, blueScreen, humBar,
/// blinds, `t_aux` temporal persistence trail mix, and real 5x7 bitmap OSD timestamp!
///
/// Uniform packing:
/// - `p0 = [amount, persistence, signalStrength, colorStripes]`
/// - `p1 = [chromaCrawl, chromaLoss, flicker, vhsSharpen]`
/// - `p2 = [interlace, staticWarp, fastForward, tracking]`
/// - `p3 = [anisotropyWarp, rgbSplit, tear, humBar]`
/// - `p4 = [blueScreen, skew, crease, ghost]`
/// - `p5 = [osd, noiseEvo, noiseOpacity, blinds]`
/// - `p6 = [snowDots, speedDots, anisoSnow, jitterX]`
/// - `p7 = [jitterY, roll, rollSpeed, glitchSeed]`
/// - `flags bit 0 = hasHistory (t_aux persistence tap)`
pub const SHADER_VHS: &str = r#"
pub(crate) fn vhs_vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p);
    f = f * f * (vec2<f32>(3.0) - 2.0 * f);
    let a = hash12(i);
    let b = hash12(i + vec2<f32>(1.0, 0.0));
    let c = hash12(i + vec2<f32>(0.0, 1.0));
    let d = hash12(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

pub(crate) fn vhs_rgb2ycbcr(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        dot(c, vec3<f32>(0.299, 0.587, 0.114)),
        dot(c, vec3<f32>(-0.168736, -0.331264, 0.5)) + 0.5,
        dot(c, vec3<f32>(0.5, -0.418688, -0.081312)) + 0.5,
    );
}

pub(crate) fn vhs_ycbcr2rgb(c: vec3<f32>) -> vec3<f32> {
    let ycc = c - vec3<f32>(0.0, 0.5, 0.5);
    return vec3<f32>(
        ycc.x + 1.402 * ycc.z,
        ycc.x - 0.344136 * ycc.y - 0.714136 * ycc.z,
        ycc.x + 1.772 * ycc.y,
    );
}

pub(crate) fn vhs_osd_row(id: u32, row: u32) -> u32 {
    let r = min(row, 6u);
    var out: u32 = 0u;
    switch (id) {
        case 1u: {
            // P
            let tbl = array<u32, 7>(31u, 17u, 17u, 31u, 1u, 1u, 1u);
            out = tbl[r];
        }
        case 2u: {
            // L
            out = select(31u, 1u, row < 6u);
        }
        case 3u: {
            // A
            let tbl = array<u32, 7>(4u, 10u, 17u, 17u, 31u, 17u, 17u);
            out = tbl[r];
        }
        case 4u: {
            // Y
            let tbl = array<u32, 7>(17u, 17u, 10u, 4u, 4u, 4u, 4u);
            out = tbl[r];
        }
        case 5u: {
            // S
            let tbl = array<u32, 7>(30u, 1u, 1u, 14u, 16u, 16u, 30u);
            out = tbl[r];
        }
        case 6u: {
            // -
            out = select(0u, 31u, row == 3u);
        }
        case 7u: {
            // :
            out = select(0u, 6u, row == 2u || row == 4u);
        }
        case 8u: {
            // Play triangle
            let tbl = array<u32, 7>(1u, 3u, 7u, 31u, 7u, 3u, 1u);
            out = tbl[r];
        }
        case 9u: {
            // 0
            let tbl = array<u32, 7>(14u, 17u, 17u, 17u, 17u, 17u, 14u);
            out = tbl[r];
        }
        case 10u: {
            // 1
            let tbl = array<u32, 7>(4u, 6u, 4u, 4u, 4u, 4u, 14u);
            out = tbl[r];
        }
        case 11u: {
            // 2
            let tbl = array<u32, 7>(14u, 16u, 8u, 4u, 2u, 1u, 31u);
            out = tbl[r];
        }
        case 12u: {
            // 3
            let tbl = array<u32, 7>(31u, 16u, 8u, 14u, 16u, 16u, 14u);
            out = tbl[r];
        }
        case 13u: {
            // 4
            let tbl = array<u32, 7>(8u, 12u, 10u, 17u, 31u, 8u, 8u);
            out = tbl[r];
        }
        case 14u: {
            // 5
            let tbl = array<u32, 7>(31u, 1u, 14u, 16u, 16u, 17u, 14u);
            out = tbl[r];
        }
        case 15u: {
            // 6
            let tbl = array<u32, 7>(14u, 1u, 1u, 14u, 17u, 17u, 14u);
            out = tbl[r];
        }
        case 16u: {
            // 7
            let tbl = array<u32, 7>(31u, 16u, 8u, 4u, 4u, 4u, 4u);
            out = tbl[r];
        }
        case 17u: {
            // 8
            let tbl = array<u32, 7>(14u, 17u, 17u, 14u, 17u, 17u, 14u);
            out = tbl[r];
        }
        case 18u: {
            // 9
            let tbl = array<u32, 7>(14u, 17u, 17u, 14u, 16u, 16u, 14u);
            out = tbl[r];
        }
        default: {
            out = 0u;
        }
    }
    return out;
}

@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let res = max(u.resolution, vec2<f32>(1.0));
    let px = vec2<f32>(1.0) / res;

    let amount = clamp(u.p0.x, 0.0, 1.0);
    let persistence = clamp(u.p0.y, 0.0, 1.0);
    let signal_str = clamp(u.p0.z, 0.0, 1.0);
    let color_stripes = clamp(u.p0.w, 0.0, 1.0);
    let chroma_crawl = clamp(u.p1.x, 0.0, 1.0);
    let chroma_loss = clamp(u.p1.y, 0.0, 1.0);
    let flicker = clamp(u.p1.z, 0.0, 1.0);
    let vhs_sharpen = clamp(u.p1.w, 0.0, 1.0);
    let interlace = clamp(u.p2.x, 0.0, 1.0);
    let static_warp = clamp(u.p2.y, 0.0, 1.0);
    let fast_fwd = clamp(u.p2.z, 0.0, 1.0);
    let tracking = clamp(u.p2.w, 0.0, 1.0);
    let aniso_warp = clamp(u.p3.x, 0.0, 1.0);
    let rgb_split = clamp(u.p3.y, 0.0, 1.0);
    let tear = clamp(u.p3.z, 0.0, 1.0);
    let hum_bar = clamp(u.p3.w, 0.0, 1.0);
    let blue_screen = clamp(u.p4.x, 0.0, 1.0);
    let skew = clamp(u.p4.y, 0.0, 1.0);
    let crease = clamp(u.p4.z, 0.0, 1.0);
    let ghost = clamp(u.p4.w, 0.0, 1.0);
    let osd = clamp(u.p5.x, 0.0, 1.0);
    let noise_evo = clamp(u.p5.y, 0.0, 1.0);
    let noise_op = clamp(u.p5.z, 0.0, 1.0);
    let blinds = clamp(u.p5.w, 0.0, 1.0);
    let snow_dots = clamp(u.p6.x, 0.0, 1.0);
    let speed_dots = clamp(u.p6.y, 0.0, 1.0);
    let aniso_snow = clamp(u.p6.z, 0.0, 1.0);
    let jitter_x = clamp(u.p6.w, 0.0, 1.0);
    let jitter_y = clamp(u.p7.x, 0.0, 1.0);
    let roll = clamp(u.p7.y, 0.0, 1.0);
    let roll_speed = max(u.p7.z, 0.0);
    let seed_off = u.p7.w;
    let has_history = select(0.0, 1.0, (u.flags & 1u) != 0u);

    let t = u.time + seed_off * 0.137;
    let frame_f = floor(t * 30.0) + seed_off * 17.0;
    let field_parity = frame_f - 2.0 * floor(frame_f * 0.5);
    let orig = sample_diffuse(in_v.v_uv);
    var uv = in_v.v_uv;
    let line_f = floor(in_v.v_uv.y * res.y);

    // 0. Per-line timing jitter + flagwave skew
    let line_r1 = hash12(vec2<f32>(line_f, frame_f));
    let line_jit_amt = jitter_x * 0.004 + tracking * 0.020 + static_warp * 0.006 + fast_fwd * 0.010;
    uv.x = uv.x + (line_r1 - 0.5) * 2.0 * line_jit_amt;
    let top_mask = smoothstep(0.28, 0.0, 1.0 - in_v.v_uv.y);
    uv.x = uv.x + top_mask * (sin(t * 3.0 + in_v.v_uv.y * 40.0) + 0.5 * sin(t * 7.7 + in_v.v_uv.y * 13.0))
        * 0.004 * (0.2 + skew * 2.2 + jitter_x * 0.5 + tracking * 1.2);

    // 1. Global jitter X/Y
    let jx = (hash12(vec2<f32>(frame_f, 17.0)) - 0.5) * 2.0 + (vhs_vnoise(vec2<f32>(t * 9.0, 3.0)) - 0.5);
    let jy = (hash12(vec2<f32>(frame_f, 91.0)) - 0.5) * 2.0 + (vhs_vnoise(vec2<f32>(7.0, t * 8.0)) - 0.5);
    uv.x = uv.x + jx * jitter_x * 0.006;
    uv.y = uv.y + jy * jitter_y * 0.006;

    // 2. Roll + seam
    var seam = 0.0;
    if (roll > 1e-3) {
        let roll_pos = roll * fract(t * roll_speed);
        let tear_pos = fract(1.0 - roll_pos);
        let d_roll = abs(fract(in_v.v_uv.y - tear_pos + 0.5) - 0.5);
        seam = (1.0 - smoothstep(0.0, 0.02 + 0.06 * roll, d_roll)) * roll;
        uv.y = fract(uv.y + roll_pos);
        uv.x = uv.x + seam * (hash12(vec2<f32>(floor(uv.y * res.y), frame_f + 5.0)) - 0.5) * 0.6;
    }

    // 2b. Tear slice lines
    if (tear > 1e-3) {
        let slice = floor(in_v.v_uv.y * 36.0);
        let tseed = floor(t * 18.0) + seed_off;
        let tear_on = step(1.0 - tear * 0.55, hash12(vec2<f32>(slice, tseed)));
        let tear_mag = (hash12(vec2<f32>(slice * 3.7, tseed + 5.0)) - 0.5) * 2.0;
        uv.x = fract(uv.x + tear_on * tear_mag * tear * 0.25);
    }

    // 3. Fast-forward sine skew + rolling noise bars
    var ff_mask = 0.0;
    if (fast_fwd > 1e-3) {
        let ff_sine = sin(uv.y * 38.0 - t * 20.0) + 0.5 * sin(uv.y * 11.0 + t * 7.0);
        uv.x = uv.x + ff_sine * 0.045 * fast_fwd;
        let c1 = fract(t * 0.45);
        let c2 = fract(t * 0.45 + 0.5);
        let d1 = abs(fract(uv.y - c1 + 0.5) - 0.5);
        let d2 = abs(fract(uv.y - c2 + 0.5) - 0.5);
        let w_ff = 0.03 + 0.10 * fast_fwd;
        ff_mask = max(1.0 - smoothstep(0.0, w_ff, d1), 1.0 - smoothstep(0.0, w_ff, d2)) * fast_fwd;
        uv.x = uv.x + ff_mask * (hash12(vec2<f32>(floor(uv.y * res.y), frame_f + 17.0)) - 0.5) * 0.35;
        uv.y = uv.y + sin(uv.x * 20.0 + t * 17.0) * 0.006 * fast_fwd;
    }

    // 4. Tracking displaced band + head-switching wobble
    var track_mask = 0.0;
    var track_outside = 0.0;
    if (tracking > 1e-3) {
        let center_tr = fract(t * 0.16);
        let dist_tr = abs(fract(uv.y - center_tr + 0.5) - 0.5);
        let edge0 = 0.004 + 0.20 * tracking;
        track_mask = (1.0 - smoothstep(0.0, edge0, dist_tr)) * tracking;
        let wob = sin(uv.y * 60.0 + t * 8.0) * 0.5 + 0.5;
        var shift_tr = (hash12(vec2<f32>(floor(uv.y * res.y), frame_f * 1.7)) - 0.5) * 0.8 + (wob - 0.5) * 0.30;
        let band_pos = clamp((uv.y - center_tr) / max(edge0, 1e-3), -1.0, 1.0);
        shift_tr = shift_tr + band_pos * 0.12 * tracking;
        let shifted_x = uv.x + shift_tr * track_mask;
        track_outside = clamp(step(shifted_x, 0.0) + step(1.0, shifted_x), 0.0, 1.0);
        uv.x = clamp(shifted_x, 0.0, 1.0);
    }

    let hs_h = 0.05 + 0.22 * tracking + 0.06 * fast_fwd;
    let hs_mask = smoothstep(hs_h, 0.0, in_v.v_uv.y);
    uv.x = uv.x + hs_mask * (hash12(vec2<f32>(line_f, frame_f + 3.0)) - 0.5) * (0.015 + 0.22 * tracking + 0.08 * fast_fwd);
    uv.x = uv.x + hs_mask * (hash12(vec2<f32>(line_f, frame_f + 43.0)) - 0.5) * static_warp * 0.10;

    // 5. StaticWarp + AnisotropyWarp + Crease
    var static_band = 0.0;
    var aniso_band = 0.0;
    if (static_warp > 1e-3) {
        let c_st = fract(t * 0.21);
        let d_st = abs(fract(uv.y - c_st + 0.5) - 0.5);
        static_band = (1.0 - smoothstep(0.0, 0.02 + 0.20 * static_warp, d_st)) * static_warp;
        uv.x = uv.x + static_band * (hash12(vec2<f32>(floor(uv.y * res.y), frame_f + 37.0)) - 0.5) * 0.5;
    }
    if (aniso_warp > 1e-3) {
        let c_an = fract(t * 0.13 + 0.5);
        let d_an = abs(fract(uv.y - c_an + 0.5) - 0.5);
        aniso_band = (1.0 - smoothstep(0.0, 0.02 + 0.20 * aniso_warp, d_an)) * aniso_warp;
        uv.x = uv.x + aniso_band * (hash12(vec2<f32>(floor(uv.y * res.y) + 61.0, frame_f + 53.0)) - 0.5) * 0.5;
        uv.y = uv.y + aniso_band * (hash12(vec2<f32>(floor(uv.x * res.x), frame_f + 71.0)) - 0.5) * 0.02;
    }
    if (crease > 1e-3) {
        let cdiag = in_v.v_uv.x * 0.6 + in_v.v_uv.y;
        let cc = fract(t * 0.10);
        let cdist = abs(fract(cdiag - cc + 0.5) - 0.5);
        let cmask = (1.0 - smoothstep(0.0, 0.01 + 0.08 * crease, cdist)) * crease;
        uv.x = uv.x + cmask * (hash12(vec2<f32>(floor(cdiag * 90.0), frame_f + 29.0)) - 0.5) * 0.4;
        uv.y = uv.y + cmask * 0.01;
    }
    uv.x = fract(uv.x);
    uv.y = clamp(uv.y, 0.0, 1.0);

    // 5c. Evolving streak-noise engine
    var evo_snow = 0.0;
    if (noise_op > 1e-3 && max(track_mask, max(ff_mask, static_band)) > 1e-3) {
        let evo_scroll = t * (14.0 + noise_evo * 90.0);
        let ny_cell = floor(in_v.v_uv.y * res.y - evo_scroll);
        let t_slice = t * (6.0 + noise_evo * 30.0);
        let t0 = floor(t_slice);
        var ts = fract(t_slice);
        ts = ts * ts * (3.0 - 2.0 * ts);
        let m0 = t0 - 997.0 * floor(t0 / 997.0);
        let m1 = (m0 + 1.0) - 997.0 * floor((m0 + 1.0) / 997.0);
        let line_evo = mix(hash12(vec2<f32>(ny_cell, m0)), hash12(vec2<f32>(ny_cell, m1)), ts);
        let egrain = hash13(vec3<f32>(floor(in_v.v_uv.x * res.x * 0.5), ny_cell, floor(t_slice * 0.5)));
        evo_snow = clamp(line_evo * 0.72 + egrain * 0.28, 0.0, 1.0);
        evo_snow = evo_snow * evo_snow * (3.0 - 2.0 * evo_snow);
    }

    // 6. Base sample + RGB split + chroma-under bleed
    let base_smp = sample_diffuse(uv);
    var base = unpremultiply(base_smp);
    if (rgb_split > 1e-3) {
        let ab = rgb_split * 0.008;
        base.r = unpremultiply(sample_diffuse(clamp(uv + vec2<f32>(ab, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)))).r;
        base.b = unpremultiply(sample_diffuse(clamp(uv - vec2<f32>(ab, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)))).b;
    }
    let ycc0 = vhs_rgb2ycbcr(base);
    var y = ycc0.x;
    let bleed_w = 1.0 + chroma_loss * 1.5;
    let c_a = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv + vec2<f32>(-px.x * 3.5 * bleed_w, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).yz;
    let c_b = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv + vec2<f32>(-px.x * 2.5 * bleed_w, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).yz;
    let c_c = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv + vec2<f32>(-px.x * 1.5 * bleed_w, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).yz;
    let c_d = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv + vec2<f32>(-px.x * 0.5 * bleed_w, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).yz;
    let c_e = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv + vec2<f32>(px.x * 0.5 * bleed_w, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).yz;
    var cbcr = c_a * 0.10 + c_b * 0.22 + c_c * 0.30 + c_d * 0.24 + c_e * 0.14;
    let blotch_amp = 0.10 + 0.25 * signal_str + 0.20 * tracking;
    let blotch = vec2<f32>(
        vhs_vnoise(vec2<f32>(uv.x * 9.0, uv.y * 9.0) + vec2<f32>(t * 0.6)) - 0.5,
        vhs_vnoise(vec2<f32>(uv.x * 9.0 + 31.0, uv.y * 9.0 + 17.0) - vec2<f32>(t * 0.5)) - 0.5,
    );
    cbcr = cbcr + blotch * blotch_amp * 0.35;

    let y_bs_l = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv - vec2<f32>(px.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).x;
    let y_bs_r = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv + vec2<f32>(px.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).x;
    y = mix(y, (y_bs_l + y * 2.0 + y_bs_r) * 0.25, 0.30);
    let dark_w = 1.0 - smoothstep(0.0, 0.45, y);
    let g_a = hash13(vec3<f32>(floor(in_v.v_uv.x * res.x), line_f, frame_f));
    let g_b = hash13(vec3<f32>(floor(in_v.v_uv.x * res.x), line_f, frame_f + 7.0));
    y = y + ((g_a * 0.65 + g_b * 0.35) - 0.5)
        * (0.03 + 0.08 * static_warp + 0.06 * tracking + 0.04 * signal_str) * (1.0 + dark_w * 0.9);

    // 7. Asymmetric VHS sharpen
    if (vhs_sharpen > 1e-3) {
        let y_ll = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv - vec2<f32>(px.x * 2.0, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).x;
        let blur_ref = y_ll * 0.15 + y_bs_l * 0.35 + y * 0.30 + y_bs_r * 0.20;
        let detail = y - blur_ref;
        let left_boost = 1.0 - smoothstep(0.30, 0.70, in_v.v_uv.x);
        y = y + clamp(detail, -0.25, 0.25) * vhs_sharpen * (0.6 + 0.9 * left_boost) * 2.0;
        let smear = y_bs_r * 0.6 + y * 0.4;
        y = mix(y, smear, smoothstep(0.60, 1.0, in_v.v_uv.x) * vhs_sharpen * 0.35);
    }

    // 8. Signal strength hue tears
    if (signal_str > 1e-3) {
        let seed_f = floor(t * 24.0) + seed_off;
        let tear_on = step(1.0 - signal_str * 0.5, hash12(vec2<f32>(line_f, seed_f)));
        let tear_len = 0.03 + 0.30 * hash12(vec2<f32>(line_f, seed_f + 11.0));
        let tear_start = hash12(vec2<f32>(line_f, seed_f + 23.0));
        let tear_mask = tear_on * step(tear_start, in_v.v_uv.x) * step(in_v.v_uv.x, tear_start + tear_len);
        let tear_phase = (hash12(vec2<f32>(line_f, 7.0)) - 0.5) * 2.0;
        cbcr = mix(cbcr, rot2(cbcr - vec2<f32>(0.5), tear_phase * 0.9 * tear_mask) + vec2<f32>(0.5), tear_mask * 0.85);
        let tear_cbcr = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv - vec2<f32>(tear_mask * 0.03, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).yz;
        cbcr = mix(cbcr, tear_cbcr, tear_mask * 0.55);
        let alt = step(1.0, line_f - 2.0 * floor(line_f * 0.5));
        let dot_row = step(0.55, fract(in_v.v_uv.x * 300.0 + alt * 0.5)) * tear_mask;
        let dot_col = select(vec2<f32>(-0.30, 0.30), vec2<f32>(0.30, -0.30), alt > 0.5);
        cbcr = cbcr + dot_row * dot_col * signal_str * (0.6 + 0.8 * abs(line_r1 - 0.5) * 2.0);
    }

    // 9. Color stripes
    if (color_stripes > 1e-3) {
        let sy = fract(in_v.v_uv.y * 2.5 - t * 0.22);
        let band_id = floor(sy * 6.0);
        let band_shift = (hash12(vec2<f32>(band_id, floor(t * 3.0))) - 0.5) * 2.0;
        cbcr = rot2(cbcr - vec2<f32>(0.5), band_shift * color_stripes * 0.8) + vec2<f32>(0.5);
        let slide = vhs_vnoise(vec2<f32>(0.0, t * 1.5)) - 0.5;
        let stripe_cbcr = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv + vec2<f32>(slide * 0.02 * color_stripes, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).yz;
        let bars = smoothstep(0.30, 0.95, sin(in_v.v_uv.y * 160.0 + t * 5.4) * 0.5 + 0.5);
        cbcr = mix(cbcr, stripe_cbcr, bars * color_stripes * 0.55);
        let rainbow = sin(in_v.v_uv.y * 220.0 + t * 30.0) * 0.5 + 0.5;
        cbcr = cbcr + vec2<f32>(rainbow - 0.5, 0.5 - rainbow) * bars * color_stripes * 0.22;
    }

    // 10. Chroma crawl
    if (chroma_crawl > 1e-3) {
        let yl2 = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv - vec2<f32>(px.x * 2.0, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).x;
        let yr2 = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv + vec2<f32>(px.x * 2.0, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).x;
        let edge = clamp(abs(y - y_bs_l) + abs(y - y_bs_r), 0.0, 1.0);
        let comb_fail = 0.45 + 1.1 * abs(line_r1 - 0.5) * 2.0 * (0.3 + jitter_x + tracking);
        let crawl = sin(in_v.v_uv.x * 420.0 + t * 28.0 + sin(in_v.v_uv.y * 90.0 + t * 6.0));
        cbcr = cbcr + vec2<f32>(crawl, -crawl) * edge * chroma_crawl * 0.45 * comb_fail;
        let chk_v = floor(in_v.v_uv.x * res.x) + line_f + field_parity;
        let checker = (chk_v - 2.0 * floor(chk_v * 0.5)) * 2.0 - 1.0;
        cbcr = cbcr + vec2<f32>(checker, -checker) * edge * chroma_crawl * 0.12 * (0.5 + 0.5 * sin(t * 25.0)) * comb_fail;
        let hf_det = clamp(abs(yl2 - yr2) + abs(y_bs_l - y_bs_r) * 0.5 - 0.08, 0.0, 1.0);
        let rb = sin(in_v.v_uv.x * 300.0 + t * 20.0 + in_v.v_uv.y * 60.0);
        cbcr = cbcr + vec2<f32>(rb, -rb) * hf_det * chroma_crawl * 0.55 * comb_fail;
        let crawl_cbcr = vhs_rgb2ycbcr(unpremultiply(sample_diffuse(clamp(uv + vec2<f32>(crawl * 0.004 * chroma_crawl, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))))).yz;
        cbcr = mix(cbcr, crawl_cbcr, chroma_crawl * 0.35);
    }

    if (track_mask > 1e-3) {
        cbcr = mix(cbcr, vec2<f32>(0.5), track_mask * 0.45);
    }
    if (tracking > 1e-3) {
        let hue_drift = tracking * 0.35 * (0.5 + 0.5 * sin(t * 2.0 + in_v.v_uv.y * 4.0));
        cbcr = rot2(cbcr - vec2<f32>(0.5), hue_drift) + vec2<f32>(0.5);
    }

    var col = vhs_ycbcr2rgb(vec3<f32>(y, cbcr));

    // 11. Chroma loss
    if (chroma_loss > 1e-3) {
        let kill = step(1.0 - chroma_loss * 0.60, hash12(vec2<f32>(line_f, floor(t * 12.0))));
        col = mix(col, vec3<f32>(luma601(col)), kill);
        col = mix(col, vec3<f32>(luma601(col)), clamp(chroma_loss * 0.70, 0.0, 1.0));
    }
    if (aniso_band > 1e-3) {
        col = mix(col, vec3<f32>(luma601(col)), aniso_band * aniso_warp * 0.55);
    }

    // 12. Dropout streaks & snow
    let quality_loss = clamp(chroma_loss * 0.7 + tracking * 0.5 + signal_str * 0.3, 0.0, 1.5);
    if (static_warp > 1e-3) {
        let spawn_base = static_warp * (0.30 + 0.70 * clamp(quality_loss, 0.0, 1.0));
        let r_on = hash12(vec2<f32>(line_f, frame_f * 1.7));
        let fp = line_f + field_parity;
        let odd_field = step(fp - 2.0 * floor(fp * 0.5), 1.0);
        let clog = 1.0 + static_warp * tracking * (odd_field * 0.9 - 0.3);
        let on = step(1.0 - spawn_base * 0.30 * clog, r_on);
        let st = hash12(vec2<f32>(line_f, frame_f * 1.7 + 11.0));
        let ln = 0.02 + 0.30 * hash12(vec2<f32>(line_f, frame_f * 1.7 + 23.0));
        let in_streak = on * step(st, in_v.v_uv.x) * step(in_v.v_uv.x, st + ln);
        let white_v = select(0.05, 0.95, hash12(vec2<f32>(line_f, frame_f + 41.0)) > 0.25);
        let tail_fade = 1.0 - clamp((in_v.v_uv.x - st) / max(ln, 1e-3), 0.0, 1.0);
        let gate = clamp(static_band + 0.35 * static_warp, 0.0, 1.0);
        col = mix(col, vec3<f32>(white_v), in_streak * gate * (0.35 + 0.65 * tail_fade));
        let line_above = unpremultiply(sample_diffuse(clamp(vec2<f32>(uv.x, uv.y - px.y), vec2<f32>(0.0), vec2<f32>(1.0))));
        col = mix(col, line_above, in_streak * gate * 0.18 * (1.0 - tail_fade));
        let dot_s = step(1.0 - spawn_base * 0.10, hash13(vec3<f32>(floor(in_v.v_uv.x * res.x * 0.5), line_f, frame_f))) * static_band;
        col = mix(col, vec3<f32>(0.95), clamp(dot_s, 0.0, 1.0));
    }
    if (fast_fwd > 1e-3) {
        let r3 = hash13(vec3<f32>(floor(in_v.v_uv.x * res.x * 0.35), floor(in_v.v_uv.y * res.y * 0.75), frame_f + 13.0));
        let sine_gate = 0.5 + 0.5 * sin(in_v.v_uv.y * 38.0 - t * 20.0);
        let dot2 = step(1.0 - fast_fwd * 0.10 * (0.4 + 0.6 * sine_gate), r3);
        col = mix(col, vec3<f32>(0.92), clamp(dot2 * fast_fwd, 0.0, 1.0));
        col = mix(col, vec3<f32>(evo_snow), ff_mask * noise_op);
        col = mix(col, vec3<f32>(luma601(col)), ff_mask * 0.35);
    }
    if (aniso_warp > 1e-3) {
        let r4 = hash13(vec3<f32>(floor(in_v.v_uv.x * res.x * 0.20), line_f, frame_f + 29.0));
        let dot3 = step(1.0 - aniso_warp * 0.10, r4) * max(aniso_band, 0.25 * aniso_warp);
        col = mix(col, vec3<f32>(0.93), clamp(dot3, 0.0, 1.0));
    }

    // 13. Tracking snow + snowDots + speedDots + anisoSnow + ghost
    if (track_mask > 1e-3) {
        col = mix(col, vec3<f32>(evo_snow), track_mask * noise_op);
        let edge_line = (1.0 - smoothstep(0.0, 0.006, abs(fract(uv.y - fract(t * 0.16) + 0.5) - 0.5) - (0.004 + 0.20 * tracking))) * tracking;
        col = mix(col, vec3<f32>(0.85), clamp(edge_line, 0.0, 1.0) * 0.5);
        col = mix(col, vec3<f32>(0.0), clamp(track_outside + track_mask * track_mask * 0.35, 0.0, 1.0));
    }
    if (snow_dots > 1e-3) {
        let dens = mix(1.0, 0.10, in_v.v_uv.y);
        let d_frame = floor(t * 12.0);
        let dcell = vec2<f32>(floor(uv.x * res.x * 0.015625), floor(uv.y * res.y * 0.0625));
        let on_d = step(1.0 - snow_dots * dens * 0.35, hash13(vec3<f32>(dcell, d_frame)));
        let dx = fract(uv.x * res.x * 0.015625);
        let dlen = 0.25 + 0.70 * hash12(vec2<f32>(dcell.x, d_frame + 3.0));
        let dscl = 0.45 + 0.55 * hash12(vec2<f32>(dcell.x + 51.0, d_frame + 13.0));
        var head = 1.0 - clamp(dx / max(dlen * dscl, 1e-3), 0.0, 1.0);
        head = head * head;
        let vis = 0.35 + 0.65 * (1.0 - smoothstep(0.0, 0.6, luma601(col)));
        col = mix(col, vec3<f32>(0.96), clamp(on_d * head, 0.0, 1.0) * vis);
    }
    if (speed_dots > 1e-3) {
        let sdrift = t * (30.0 + 60.0 * speed_dots);
        let scell = vec2<f32>(floor((uv.x * res.x - sdrift) * 0.08), floor(uv.y * res.y * 0.5));
        let on_s = step(1.0 - speed_dots * 0.18, hash13(vec3<f32>(scell, floor(t * 20.0))));
        let sx = fract((uv.x * res.x - sdrift) * 0.08);
        let slen = 0.3 + 0.6 * hash12(vec2<f32>(scell.x, floor(t * 20.0) + 5.0));
        let svis = 0.35 + 0.65 * (1.0 - smoothstep(0.0, 0.6, luma601(col)));
        col = mix(col, vec3<f32>(0.96), clamp(on_s * step(sx, slen), 0.0, 1.0) * svis);
    }
    if (aniso_snow > 1e-3) {
        let l1 = fract(t * 0.07);
        let l2 = fract(t * 0.07 + 0.5);
        let ld1 = abs(fract(uv.y - l1 + 0.5) - 0.5);
        let ld2 = abs(fract(uv.y - l2 + 0.5) - 0.5);
        let lw = 0.004 + 0.012 * aniso_snow;
        let lmask = max(1.0 - smoothstep(0.0, lw, ld1), 1.0 - smoothstep(0.0, lw, ld2)) * aniso_snow;
        let acell = vec2<f32>(floor((uv.x * res.x - t * 6.0) * 0.0104167), floor(uv.y * res.y * 0.0416667));
        let a_frame = floor(t * 14.0);
        let on_a = step(1.0 - lmask * 0.85, hash13(vec3<f32>(acell, a_frame)));
        let ax = fract((uv.x * res.x - t * 6.0) * 0.0104167);
        let alen = 0.2 + 0.75 * hash12(vec2<f32>(acell.x, a_frame + 4.0));
        let ahead = pow(1.0 - clamp(ax / max(alen, 1e-3), 0.0, 1.0), 2.0);
        col = mix(col, vec3<f32>(0.97), clamp(on_a * ahead, 0.0, 1.0) * lmask);
    }
    if (ghost > 1e-3) {
        let gecho = unpremultiply(sample_diffuse(clamp(uv - vec2<f32>(0.02 + 0.05 * ghost, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
        col = mix(col, max(col, gecho * 0.85), ghost * 0.55);
    }

    // 14. Flicker + Blue Screen + Hum Bar
    if (flicker > 1e-3) {
        let agc = (vhs_vnoise(vec2<f32>(t * 0.7, 0.0)) - 0.5) * 2.0;
        let fr = hash12(vec2<f32>(frame_f, 5.0)) - 0.5;
        col = col * (1.0 + agc * flicker * 0.25) * (1.0 + fr * flicker * 0.30);
        let flash_w = step(1.0 - flicker * 0.06, hash12(vec2<f32>(floor(t * 8.0), 3.0)));
        let flash_b = step(1.0 - flicker * 0.06, hash12(vec2<f32>(floor(t * 8.0), 9.0)));
        let vgrad = 0.5 + 0.5 * sin(in_v.v_uv.y * PI + t * 2.0);
        col = mix(col, vec3<f32>(1.0, 0.96, 1.0), clamp(flash_w * flicker * (0.35 + 0.65 * vgrad), 0.0, 1.0) * 0.85);
        col = mix(col, vec3<f32>(0.0), clamp(flash_b * flicker * (0.35 + 0.65 * (1.0 - vgrad)), 0.0, 1.0) * 0.85);
    }
    if (blue_screen > 1e-3) {
        let bsn = hash13(vec3<f32>(floor(in_v.v_uv * res * 0.5), frame_f + 51.0));
        let blue = vec3<f32>(0.02, 0.05, 0.65) * (0.85 + 0.30 * bsn) + col * 0.12 * (1.0 - blue_screen * 0.7);
        col = mix(col, blue, blue_screen);
    }
    if (hum_bar > 1e-3) {
        let hb_pos = fract(t * 0.12);
        let hb_dist = abs(fract(in_v.v_uv.y - hb_pos + 0.5) - 0.5);
        let hb = (1.0 - smoothstep(0.0, 0.10 + 0.25 * hum_bar, hb_dist)) * hum_bar;
        col = col * (1.0 + hb * 0.18);
    }

    // 15. Blinds + temporal persistence tap (`t_aux`)
    if (blinds > 1e-3) {
        let blind = step(0.5, fract(in_v.v_uv.y * res.y * 0.5));
        col = col * (1.0 - blinds * blind * 0.5);
    }
    if (has_history > 0.5) {
        let prev = unpremultiply(sample_aux(clamp(in_v.v_uv + vec2<f32>(0.0, 0.004 * roll), vec2<f32>(0.0), vec2<f32>(1.0))));
        let frame_mix = clamp((0.25 + persistence) * interlace * has_history * amount, 0.0, 0.85);
        col = mix(col, prev, frame_mix);
    }
    if (seam > 1e-3) {
        let sn = hash13(vec3<f32>(floor(in_v.v_uv * res), frame_f + 61.0));
        col = mix(col, vec3<f32>(0.72 + 0.28 * sn), clamp(seam, 0.0, 1.0) * 0.55);
    }
    col = col + vec3<f32>((hash13(vec3<f32>(floor(in_v.v_uv * res) + vec2<f32>(5.0), frame_f + 83.0)) - 0.5) * 0.028);

    // 16. Real 5x7 bitmap OSD ("PLAY >" / "SP H:MM:SS")
    if (osd > 1e-3) {
        let opx = vec2<f32>(in_v.v_uv.x * res.x, (1.0 - in_v.v_uv.y) * res.y);
        let f_s = max(2.0, res.y / 240.0);
        let o_org = vec2<f32>(res.x * 0.035, res.y * 0.045);
        let ocell = vec2<f32>(6.0 * f_s, 9.0 * f_s);
        let rel = (opx - o_org) / ocell;
        let o_line = floor(rel.y);
        let o_row = fract(rel.y) * 9.0;
        let o_idx = floor(rel.x);
        let o_col = fract(rel.x) * 6.0;
        let o_len = select(10.0, 5.0, o_line < 0.5);
        let in_text = o_line >= 0.0 && o_line < 2.0 && o_idx >= 0.0 && o_idx < o_len && o_row < 7.0 && o_col < 5.0;
        if (in_text) {
            let tt = max(u.time, 0.0);
            let dh = u32(floor(tt / 3600.0)) % 10u;
            let dm = u32(floor((tt - 3600.0 * floor(tt / 3600.0)) / 60.0));
            let ds = u32(floor(tt - 60.0 * floor(tt / 60.0)));
            let blink = fract(tt) >= 0.5;
            let idx_u = u32(o_idx);
            var ch_id: u32 = 0u;
            if (o_line < 0.5) {
                let row0 = array<u32, 5>(1u, 2u, 3u, 4u, 8u);
                ch_id = row0[min(idx_u, 4u)];
            } else {
                let row1 = array<u32, 10>(
                    5u, 1u, 0u, 9u + dh, 7u, 9u + (dm / 10u), 9u + (dm % 10u), 7u, 9u + (ds / 10u), 9u + (ds % 10u)
                );
                ch_id = row1[min(idx_u, 9u)];
            }
            if (ch_id == 7u && !blink) {
                ch_id = 0u;
            }
            let bits = vhs_osd_row(ch_id, u32(floor(o_row)));
            let obit = f32((bits >> u32(floor(o_col))) & 1u);
            col = mix(col, vec3<f32>(0.95), obit * osd * 0.92);
        }
    }

    let orig_rgb = unpremultiply(orig);
    let final_rgb = clamp(mix(orig_rgb, clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), amount), vec3<f32>(0.0), vec3<f32>(1.0));
    return premultiply(final_rgb, orig.a);
}
"#;
