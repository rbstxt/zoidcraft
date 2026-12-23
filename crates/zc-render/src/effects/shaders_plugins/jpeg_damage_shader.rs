/// JPEG Damage (`jpegdamage`, OpenZoid Legacy / Sapphire S_JpegDamage).
/// Real 4-pass separable 8x8 DCT/IDCT pipeline (`Rgba16Float` intermediate targets):
/// - `pass_idx == 0u`: Horizontal 8-tap forward DCT (`t_diffuse -> stage0`, RGB = signed YCbCr).
/// - `pass_idx == 1u`: Vertical 8-tap forward DCT + frequency-band scaling (`allFreq`, `xFreq`,
///   `yFreq`, `lowFreq`, `midFreq`, `highFreq`, `affectLuma`, `affectChroma`) + exact JPEG Q50
///   luma/chroma quantization tables + bitstream corruption (`errRate`, `errDensity`, `errAmp`,
///   `errCoherence`, `jitterFrames`, `randSeed`).
/// - `pass_idx == 2u`: Vertical 8-tap inverse DCT.
/// - `pass_idx == 3u`: Horizontal 8-tap inverse DCT + `ycbcr2rgb` + post-tone (`scaleLights`,
///   `offsetDarks`, `saturation`) + `amount` blend onto `t_diffuse` (`t_aux` = stage2).
///
/// Uniforms:
/// - `p0 = [quality (0.01..1), amount, resFactor, resRelX]`
/// - `p1 = [allFreq, xFreq, yFreq, lowFreq]`
/// - `p2 = [midFreq, highFreq, affectLuma, affectChroma]`
/// - `p3 = [errRate, errDensity, errAmp, errCoherence]`
/// - `p4 = [jitterFrames, randSeed, scaleLights, offsetDarks]`
/// - `p5 = [saturation, lowW, lowH, effTime]`
pub const SHADER_JPEG_DAMAGE: &str = r#"
pub(crate) fn jd_vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p);
    f = f * f * (vec2<f32>(3.0) - 2.0 * f);
    let a = hash12(i);
    let b = hash12(i + vec2<f32>(1.0, 0.0));
    let c = hash12(i + vec2<f32>(0.0, 1.0));
    let d = hash12(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

pub(crate) fn jd_rgb2ycbcr(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        dot(c, vec3<f32>(0.299, 0.587, 0.114)),
        dot(c, vec3<f32>(-0.168736, -0.331264, 0.5)) + 0.5,
        dot(c, vec3<f32>(0.5, -0.418688, -0.081312)) + 0.5,
    );
}

pub(crate) fn jd_ycbcr2rgb(c: vec3<f32>) -> vec3<f32> {
    let ycc = c - vec3<f32>(0.0, 0.5, 0.5);
    return vec3<f32>(
        ycc.x + 1.402 * ycc.z,
        ycc.x - 0.344136 * ycc.y - 0.714136 * ycc.z,
        ycc.x + 1.772 * ycc.y,
    );
}

pub(crate) fn jd_quant_luma(idx: u32) -> f32 {
    let qt = array<f32, 64>(
        16.0, 11.0, 10.0, 16.0, 24.0, 40.0, 51.0, 61.0,
        12.0, 12.0, 14.0, 19.0, 26.0, 58.0, 60.0, 55.0,
        14.0, 13.0, 16.0, 24.0, 40.0, 57.0, 69.0, 56.0,
        14.0, 17.0, 22.0, 29.0, 51.0, 87.0, 80.0, 62.0,
        18.0, 22.0, 37.0, 56.0, 68.0, 109.0, 103.0, 77.0,
        24.0, 35.0, 55.0, 64.0, 81.0, 104.0, 113.0, 92.0,
        49.0, 64.0, 78.0, 87.0, 103.0, 121.0, 120.0, 101.0,
        72.0, 92.0, 95.0, 98.0, 112.0, 100.0, 103.0, 99.0,
    );
    return qt[min(idx, 63u)];
}

pub(crate) fn jd_quant_chroma(idx: u32) -> f32 {
    if (idx >= 32u) {
        return 99.0;
    }
    let qt = array<f32, 32>(
        17.0, 18.0, 24.0, 47.0, 99.0, 99.0, 99.0, 99.0,
        18.0, 21.0, 26.0, 66.0, 99.0, 99.0, 99.0, 99.0,
        24.0, 26.0, 56.0, 99.0, 99.0, 99.0, 99.0, 99.0,
        47.0, 66.0, 99.0, 99.0, 99.0, 99.0, 99.0, 99.0,
    );
    return qt[idx];
}

pub(crate) fn jd_round(x: f32) -> f32 {
    return select(ceil(x - 0.5), floor(x + 0.5), x >= 0.0);
}

@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let low_res = max(u.p5.yz, vec2<f32>(1.0));
    let dct_dims = vec2<f32>(textureDimensions(t_diffuse, 0));

    // Pass 0: Row 8-tap forward DCT into padded-multiple-of-8 Rgba16Float buffer
    if (u.pass_idx == 0u) {
        let p = floor(in_v.v_uv * u.resolution);
        let blk = floor(p / 8.0) * 8.0;
        let freq = p - blk;
        var acc = vec3<f32>(0.0);
        for (var i: i32 = 0; i < 8; i = i + 1) {
            let sx = clamp(blk.x + f32(i), 0.0, low_res.x - 1.0);
            let sy = clamp(blk.y + freq.y, 0.0, low_res.y - 1.0);
            let tuv = (vec2<f32>(sx, sy) + vec2<f32>(0.5)) / low_res;
            let src_rgb = unpremultiply(sample_diffuse(clamp(tuv, vec2<f32>(0.0), vec2<f32>(1.0))));
            let ycc = (jd_rgb2ycbcr(src_rgb) - vec3<f32>(0.5)) * 255.0;
            acc = acc + ycc * cos((2.0 * f32(i) + 1.0) * freq.x * PI / 16.0);
        }
        return vec4<f32>(acc, 1.0);
    }

    // Pass 1: Column 8-tap forward DCT + frequency band scaling + quantization + bitstream errors
    if (u.pass_idx == 1u) {
        let p = floor(in_v.v_uv * u.resolution);
        let blk = floor(p / 8.0) * 8.0;
        let freq = p - blk;
        var acc = vec3<f32>(0.0);
        for (var j: i32 = 0; j < 8; j = j + 1) {
            let tuv = (blk + vec2<f32>(freq.x, f32(j)) + vec2<f32>(0.5)) / max(dct_dims, vec2<f32>(1.0));
            let row_c = sample_diffuse(clamp(tuv, vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
            acc = acc + row_c * cos((2.0 * f32(j) + 1.0) * freq.y * PI / 16.0);
        }
        let cu = select(1.0, 0.70710678, freq.x < 0.5);
        let cv = select(1.0, 0.70710678, freq.y < 0.5);
        var res_c = acc * (0.25 * cu * cv);

        var m = u.p1.x; // allFreq
        if (freq.x >= 0.5) {
            m = m * u.p1.y; // xFreq
        }
        if (freq.y >= 0.5) {
            m = m * u.p1.z; // yFreq
        }
        let sb = freq.x + freq.y;
        if (sb <= 2.5) {
            m = m * u.p1.w; // lowFreq
        } else if (sb <= 6.5) {
            m = m * u.p2.x; // midFreq
        } else {
            m = m * u.p2.y; // highFreq
        }
        let e_l = max(1.0 + (m - 1.0) * u.p2.z, 0.0);
        let e_c = max(1.0 + (m - 1.0) * u.p2.w, 0.0);

        let qq = clamp(u.p0.x, 0.01, 1.0) * 100.0;
        let q_scale = select(200.0 - 2.0 * qq, 5000.0 / qq, qq < 50.0);
        let q_idx = u32(clamp(freq.y, 0.0, 7.0)) * 8u + u32(clamp(freq.x, 0.0, 7.0));
        let q_l = max(floor((jd_quant_luma(q_idx) * q_scale + 50.0) / 100.0), 1.0);
        let q_c = max(floor((jd_quant_chroma(q_idx) * q_scale + 50.0) / 100.0), 1.0);

        res_c = vec3<f32>(
            jd_round(res_c.x * e_l / q_l) * q_l,
            jd_round(res_c.y * e_c / q_c) * q_c,
            jd_round(res_c.z * e_c / q_c) * q_c,
        );

        let err_rate = u.p3.x;
        let err_density = clamp(u.p3.y, 0.0, 1.0);
        let err_amp = u.p3.z;
        let err_coh = u.p3.w;
        let jitter_frames = u.p4.x;
        let rand_seed = u.p4.y;
        let eff_t = u.p5.w;

        let err_frame = select(floor(floor(eff_t * 30.0) / max(jitter_frames, 1.0)), 0.0, jitter_frames < 0.5);
        let bseed = blk * 0.731 + vec2<f32>(rand_seed * 91.7, rand_seed * 47.3) + vec2<f32>(err_frame * 13.73, err_frame * 7.31);
        let bh = hash12(bseed);
        let cn = jd_vnoise(blk * 0.13 + bseed * 0.31);
        let gate = mix(bh, cn, clamp(err_coh * 0.25, 0.0, 1.0));
        if (err_rate > 1e-3 && gate >= (1.0 - err_density)) {
            let slot_p = clamp(err_rate / 6.0, 0.0, 1.0);
            let err_gain = err_amp * (1.0 + err_rate * 0.25);
            for (var s: i32 = 0; s < 6; s = s + 1) {
                let fs = f32(s);
                let h1 = hash12(bseed + vec2<f32>(fs * 17.17, fs * 9.31));
                if (h1 < slot_p) {
                    let h2 = hash12(bseed + vec2<f32>(fs * 5.37 + 3.1, fs * 11.7 + 7.7));
                    let h3 = hash12(bseed + vec2<f32>(fs * 3.71 + 9.2, fs * 7.97 + 1.3));
                    let h4 = hash12(bseed + vec2<f32>(fs * 13.1 + 5.5, fs * 1.93 + 4.4));
                    let h5 = hash12(bseed + vec2<f32>(fs * 8.77 + 2.2, fs * 4.23 + 6.6));
                    let picked = min(floor(vec2<f32>(h2, h3) * 8.0), vec2<f32>(7.0));
                    if (abs(picked.x - freq.x) < 0.5 && abs(picked.y - freq.y) < 0.5) {
                        res_c = res_c + vec3<f32>(
                            (h4 - 0.5) * 2.0 * err_gain * q_l,
                            (h5 - 0.5) * 2.0 * err_gain * q_c,
                            (h4 + h5 - 1.0) * err_gain * q_c,
                        );
                    }
                }
            }
        }
        return vec4<f32>(res_c, 1.0);
    }

    // Pass 2: Column 8-tap inverse DCT
    if (u.pass_idx == 2u) {
        let p = floor(in_v.v_uv * u.resolution);
        let blk = floor(p / 8.0) * 8.0;
        let local = p - blk;
        var acc = vec3<f32>(0.0);
        for (var v: i32 = 0; v < 8; v = v + 1) {
            let cv = select(1.0, 0.70710678, v == 0);
            let tuv = (blk + vec2<f32>(local.x, f32(v)) + vec2<f32>(0.5)) / max(dct_dims, vec2<f32>(1.0));
            let c_val = sample_diffuse(clamp(tuv, vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
            acc = acc + c_val * (cv * cos((2.0 * local.y + 1.0) * f32(v) * PI / 16.0));
        }
        return vec4<f32>(acc, 1.0);
    }

    // Pass 3: Row 8-tap inverse DCT + post-tone + blend onto original
    let orig = sample_diffuse(in_v.v_uv);
    let orig_rgb = unpremultiply(orig);
    let aux_dims = max(vec2<f32>(textureDimensions(t_aux, 0)), vec2<f32>(1.0));
    let low_coord = clamp(floor(clamp(in_v.v_uv, vec2<f32>(0.0), vec2<f32>(0.999999)) * low_res), vec2<f32>(0.0), low_res - vec2<f32>(1.0));
    let blk = floor(low_coord / 8.0) * 8.0;
    let local = low_coord - blk;

    var acc = vec3<f32>(0.0);
    for (var u_idx: i32 = 0; u_idx < 8; u_idx = u_idx + 1) {
        let cu = select(1.0, 0.70710678, u_idx == 0);
        let tuv = (blk + vec2<f32>(f32(u_idx), local.y) + vec2<f32>(0.5)) / aux_dims;
        let col_c = sample_aux(clamp(tuv, vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
        acc = acc + col_c * (cu * cos((2.0 * local.x + 1.0) * f32(u_idx) * PI / 16.0));
    }
    var dmg = clamp(jd_ycbcr2rgb((acc * 0.25) / 255.0 + vec3<f32>(0.5)), vec3<f32>(0.0), vec3<f32>(1.0));
    dmg = dmg * u.p4.z; // scaleLights
    let lum0 = luma601(dmg);
    dmg = dmg + vec3<f32>(u.p4.w * (1.0 - lum0)); // offsetDarks
    let lum1 = luma601(clamp(dmg, vec3<f32>(0.0), vec3<f32>(1.0)));
    dmg = clamp(mix(vec3<f32>(lum1), dmg, u.p5.x), vec3<f32>(0.0), vec3<f32>(1.0)); // saturation

    let out_rgb = mix(orig_rgb, dmg, clamp(u.p0.y, 0.0, 1.0));
    return premultiply(out_rgb, orig.a);
}
"#;
