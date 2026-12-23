/// ASCII (`ascii`, OpenZoid Legacy).
/// Character-cell resampling with multiple selectable charsets (`0=standard`, `1=blocks`,
/// `2=detailed`, `3=minimal`, `4=custom`), font family modulation (`fontFamily`),
/// 5 color modes (`0=band` using black/white/grey/alpha colors, `1=footage`, `2=duotone`,
/// `3=mono`, `4=invert`), plus sine wave, FBM/value noise, scroll trails, and glitch cuts!
///
/// Uniforms:
/// - `p0 = [cellW, cellH, brightness, contrast]`
/// - `p1 = [charset (0..4), fontFamily (0..4), randomScale, noiseIntensity]`
/// - `p2 = [sineSpeed, sineFreq, sineSize, sineIntensity]`
/// - `p3 = [noiseScale, noiseSpeed, noiseOctaves, noisePersistence]`
/// - `p4 = [scrollWaves, scrollSpeed, glitchAmount, glitchSpeed]`
/// - `p5 = [blackOpacity, whiteOpacity, greyOpacity, alphaOpacity]`
/// - `c0 = fgColor / duotoneLight / monoColor`, `c1 = bgColor / duotoneDark`,
///   `c2 = blackBandColor`, `c3 = greyBandColor`
/// - `u.mode = colorMode (0..4)`,
/// - `flags`: bit 0=randomChars, bit 1=sineEnable, bit 2=sineRadial, bit 3=noiseEnable,
///   bit 4=noiseTurbulent, bit 5=scrollEnable, bit 6=glitchEnable.
pub const SHADER_ASCII: &str = r#"
pub(crate) fn ascii_vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p);
    f = f * f * (vec2<f32>(3.0) - 2.0 * f);
    let a = hash12(i);
    let b = hash12(i + vec2<f32>(1.0, 0.0));
    let c = hash12(i + vec2<f32>(0.0, 1.0));
    let d = hash12(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

pub(crate) fn ascii_fbm(p_in: vec2<f32>, octaves: i32, pers: f32, turb: bool) -> f32 {
    var total = 0.0;
    var amp = 1.0;
    var norm = 0.0;
    var p = p_in;
    let n_oct = clamp(octaves, 1, 6);
    for (var o: i32 = 0; o < 6; o = o + 1) {
        if (o >= n_oct) {
            break;
        }
        var n = ascii_vnoise(p);
        if (turb) {
            n = abs(n * 2.0 - 1.0);
        }
        total = total + n * amp;
        norm = norm + amp;
        amp = amp * pers;
        p = p * 2.03 + vec2<f32>(11.3, 7.7);
    }
    return total / max(norm, 1e-4);
}

pub(crate) fn ascii_custom_bit(band: u32, gx: u32, gy: u32) -> f32 {
    var lo_f = 0.0;
    var hi_f = 0.0;
    switch (band) {
        case 0u: { lo_f = u.p6.x; hi_f = u.p6.y; }
        case 1u: { lo_f = u.p6.z; hi_f = u.p6.w; }
        case 2u: { lo_f = u.p7.x; hi_f = u.p7.y; }
        case 3u: { lo_f = u.p7.z; hi_f = u.p7.w; }
        case 4u: { lo_f = u.m0.x; hi_f = u.m0.y; }
        case 5u: { lo_f = u.m0.z; hi_f = u.m0.w; }
        case 6u: { lo_f = u.m1.x; hi_f = u.m1.y; }
        default: { lo_f = u.m1.z; hi_f = u.m1.w; }
    }
    let packed = select(u32(round(max(hi_f, 0.0))), u32(round(max(lo_f, 0.0))), gy < 4u);
    let shift = select((gy - 4u) * 5u, gy * 5u, gy < 4u);
    let row = (packed >> shift) & 31u;
    return f32((row >> (4u - gx)) & 1u);
}

pub(crate) fn ascii_raw_bit(charset: u32, band: u32, gx: u32, gy: u32) -> f32 {
    if (gx >= 5u || gy >= 7u) {
        return 0.0;
    }

    // Charset 0 (standard): per-luminance-band fill characters packed into the glyph LUT.
    // Slot order is alpha, black, grey, white and is packed on the CPU from the effect's text properties.
    if (charset == 0u) {
        return ascii_custom_bit(min(band, 7u), gx, gy);
    }

    // Charset 4 (custom): luminance ramp packed into the same glyph LUT.
    if (charset == 4u) {
        return ascii_custom_bit(min(band, 7u), gx, gy);
    }

    // Charset 1 (blocks): Unicode shade ramp (space, 25%, 50%, 75%, full).
    if (charset == 1u) {
        let lvl = min(band, 4u);
        if (lvl == 0u) {
            return 0.0;
        }
        if (lvl == 1u) {
            return select(0.0, 1.0, ((gx + gy) % 2u == 0u) && (gy % 2u == 0u));
        }
        if (lvl == 2u) {
            return select(0.0, 1.0, (gx + gy) % 2u == 0u);
        }
        if (lvl == 3u) {
            return select(0.0, 1.0, !(((gx + gy) % 2u == 0u) && (gy % 2u == 0u)));
        }
        return 1.0;
    }

    // Charset 3 (minimal): blank below half luminance, `@` at or above it.
    if (charset == 3u) {
        if (band == 0u) {
            return 0.0;
        }
        var rows_at = array<u32, 7>(14u, 17u, 23u, 21u, 23u, 16u, 14u);
        return f32((rows_at[gy] >> (4u - gx)) & 1u);
    }

    // Charset 2 (detailed): Zoidium's ten-step `" .:-=+*#%@"` luminance ramp.
    var bits: u32 = 0u;
    switch (min(band, 9u)) {
        case 0u: { bits = 0u; }
        case 1u: { var r = array<u32, 7>(0u, 0u, 0u, 0u, 0u, 12u, 12u); bits = r[gy]; }
        case 2u: { var r = array<u32, 7>(0u, 12u, 12u, 0u, 12u, 12u, 0u); bits = r[gy]; }
        case 3u: { var r = array<u32, 7>(0u, 0u, 0u, 14u, 0u, 0u, 0u); bits = r[gy]; }
        case 4u: { var r = array<u32, 7>(0u, 0u, 31u, 0u, 31u, 0u, 0u); bits = r[gy]; }
        case 5u: { var r = array<u32, 7>(0u, 4u, 4u, 31u, 4u, 4u, 0u); bits = r[gy]; }
        case 6u: { var r = array<u32, 7>(0u, 21u, 14u, 31u, 14u, 21u, 0u); bits = r[gy]; }
        case 7u: { var r = array<u32, 7>(10u, 31u, 10u, 10u, 31u, 10u, 10u); bits = r[gy]; }
        case 8u: { var r = array<u32, 7>(25u, 26u, 4u, 4u, 11u, 19u, 0u); bits = r[gy]; }
        default: { var r = array<u32, 7>(14u, 17u, 23u, 21u, 23u, 16u, 14u); bits = r[gy]; }
    }
    return f32((bits >> (4u - gx)) & 1u);
}

pub(crate) fn ascii_glyph_bit(charset: u32, band: u32, gx: u32, gy: u32, font_style: u32) -> f32 {
    if (gx >= 5u || gy >= 7u) {
        return 0.0;
    }
    let base = ascii_raw_bit(charset, band, gx, gy);

    // The GPU representation is a compact 5x7 cell bitmap. Family branches preserve the
    // saved OpenZoid family index while approximating each family's stroke character.
    // 0 = consolas (plain), 1 = courier (typewriter terminals), 2 = monospace (plain),
    // 3 = source code pro (lighter), 4 = serif.
    if (font_style == 0u || font_style == 2u) {
        return base;
    }
    if (font_style == 1u) {
        if (base > 0.5) {
            return 0.82;
        }
        if ((gy == 0u || gy == 6u) && band >= 1u) {
            let near_y = select(5u, 1u, gy == 0u);
            let stem = ascii_raw_bit(charset, band, gx, near_y);
            let stem_l = select(0.0, ascii_raw_bit(charset, band, gx - 1u, near_y), gx > 0u);
            let stem_r = select(0.0, ascii_raw_bit(charset, band, gx + 1u, near_y), gx + 1u < 5u);
            return select(0.0, 0.82, stem > 0.5 || stem_l > 0.5 || stem_r > 0.5);
        }
        return 0.0;
    }
    if (font_style == 3u) {
        if (base < 0.5) {
            return 0.0;
        }
        let has_l = select(0.0, ascii_raw_bit(charset, band, gx - 1u, gy), gx > 0u);
        let has_r = select(0.0, ascii_raw_bit(charset, band, gx + 1u, gy), gx + 1u < 5u);
        let interior_h = has_l > 0.5 && has_r > 0.5 && (gy % 2u == 0u);
        return select(select(0.68, 0.92, (gy % 2u) == 1u), 0.38, interior_h);
    }
    if (base > 0.5) {
        return 1.0;
    }
    if ((gy == 0u || gy == 6u) && band >= 1u) {
        let stem_near = select(ascii_raw_bit(charset, band, gx, 5u), ascii_raw_bit(charset, band, gx, 1u), gy == 0u);
        let stem_l = select(0.0, select(ascii_raw_bit(charset, band, gx - 1u, 5u), ascii_raw_bit(charset, band, gx - 1u, 1u), gy == 0u), gx > 0u);
        let stem_r = select(0.0, select(ascii_raw_bit(charset, band, gx + 1u, 5u), ascii_raw_bit(charset, band, gx + 1u, 1u), gy == 0u), gx + 1u < 5u);
        return select(0.0, 1.0, stem_near > 0.5 || stem_l > 0.5 || stem_r > 0.5);
    }
    return 0.0;
}

@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let res = max(u.resolution, vec2<f32>(1.0));
    let cell_sz = max(u.p0.xy, vec2<f32>(2.0));
    var px = in_v.v_uv * res;
    let t = u.time;

    // Horizontal glitch cuts
    if ((u.flags & 64u) != 0u && u.p4.z > 0.5) {
        let g_band = floor(in_v.v_uv.y * 24.0);
        let g_tick = floor(t * max(u.p4.w, 0.1) * 6.0);
        let g_h = hash12(vec2<f32>(g_band, g_tick));
        if (g_h > 0.78) {
            let g_dir = hash12(vec2<f32>(g_band * 3.1, g_tick + 7.0)) * 2.0 - 1.0;
            px.x = px.x + g_dir * u.p4.z;
        }
    }

    // Sine wave displacement
    if ((u.flags & 2u) != 0u && u.p2.w > 1e-4) {
        let phase = select(
            in_v.v_uv.y * u.p2.y * TAU + t * u.p2.x * 3.0,
            length(in_v.v_uv - vec2<f32>(0.5)) * u.p2.y * 12.0 - t * u.p2.x * 3.0,
            (u.flags & 4u) != 0u,
        );
        let amp = u.p2.z * u.p2.w * 0.6;
        px.x = px.x + sin(phase) * amp;
        px.y = px.y + cos(phase) * amp * 0.5;
    }

    // Vertical scroll trails
    if ((u.flags & 32u) != 0u) {
        let col_id = floor(px.x / cell_sz.x);
        let wave_off = sin(col_id * 0.35 * max(u.p4.x, 1.0)) * 40.0 + t * u.p4.y * 45.0;
        px.y = px.y + wave_off;
    }

    // Advanced FBM / value noise displacement
    if ((u.flags & 8u) != 0u) {
        let n_sc = max(u.p3.x, 0.1) * 4.0;
        let n_p = in_v.v_uv * n_sc + vec2<f32>(t * u.p3.y * 0.5, -t * u.p3.y * 0.35);
        let n_x = ascii_fbm(n_p, i32(round(u.p3.z)), u.p3.w, (u.flags & 16u) != 0u) - 0.5;
        let n_y = ascii_fbm(n_p + vec2<f32>(19.3, 41.7), i32(round(u.p3.z)), u.p3.w, (u.flags & 16u) != 0u) - 0.5;
        px = px + vec2<f32>(n_x, n_y) * cell_sz * 2.5;
    }

    let cell_id = floor(px / cell_sz);
    let cell_uv = (cell_id + vec2<f32>(0.5)) * cell_sz / res;
    let sampled = sample_diffuse(clamp(cell_uv, vec2<f32>(0.0), vec2<f32>(1.0)));
    let rgb = unpremultiply(sampled);

    var lum_raw = luma601(rgb);
    if (u.p1.w > 1e-4) {
        lum_raw = lum_raw + (hash13(vec3<f32>(cell_id, floor(u.frame))) - 0.5) * u.p1.w;
    }
    var lum = clamp((lum_raw - 0.5) * u.p0.w + 0.5 + u.p0.z, 0.0, 1.0);
    if (u.mode == 4u || (u.flags & 256u) != 0u) {
        lum = 1.0 - lum;
    }
    var charset = u32(round(u.p1.x));
    var glyph_band = min(u32(floor(lum * 8.0)), 7u);
    if ((u.flags & 1u) != 0u) {
        // Random symbols use the detailed bitmap set, while the cell hash chooses the symbol.
        charset = 2u;
        glyph_band = min(u32(floor(hash13(vec3<f32>(cell_id, floor(u.frame))) * 8.0)), 7u);
    } else if (charset == 0u) {
        // Standard: alpha, black, grey, white band fill characters.
        if (lum < 0.03) {
            glyph_band = 0u;
        } else if (lum < 0.33) {
            glyph_band = 1u;
        } else if (lum < 0.66) {
            glyph_band = 2u;
        } else {
            glyph_band = 3u;
        }
    } else if (charset == 1u) {
        glyph_band = min(u32(floor(lum * 5.0)), 4u);
    } else if (charset == 2u) {
        glyph_band = min(u32(floor(lum * 10.0)), 9u);
    } else if (charset == 3u) {
        glyph_band = select(0u, 1u, lum >= 0.5);
    } else {
        glyph_band = min(u32(floor(lum * 8.0)), 7u);
    }

    var local = fract(px / cell_sz);
    let char_fit = clamp(f32(u.extra & 255u) / max(min(cell_sz.x, cell_sz.y), 1.0), 0.15, 4.0);
    local = (local - vec2<f32>(0.5)) / char_fit + vec2<f32>(0.5);
    if (u.p1.z > 1e-3) {
        let sc = 1.0 + (hash12(cell_id + vec2<f32>(floor(u.frame) * 0.25, 3.7)) - 0.5) * u.p1.z;
        local = (local - vec2<f32>(0.5)) / max(sc, 0.25) + vec2<f32>(0.5);
    }
    let in_glyph = local.x >= 0.0 && local.x < 1.0 && local.y >= 0.0 && local.y < 1.0;
    let gx = min(u32(floor(clamp(local.x, 0.0, 0.999) * 5.0)), 4u);
    let gy = min(u32(floor((1.0 - clamp(local.y, 0.0, 0.999)) * 7.0)), 6u);
    let font_style = u32(round(u.p1.y));
    let cov = select(0.0, ascii_glyph_bit(charset, glyph_band, gx, gy, font_style), in_glyph);

    var fg = u.c0.xyz;
    var bg = u.c1.xyz;
    var band_op = 1.0;
    switch (u.mode) {
        case 0u: {
            // Band colors: alpha (<0.03), black (<0.33), grey (<0.66), white (>=0.66)
            if (lum < 0.03) {
                fg = u.c1.xyz;
                band_op = u.p5.w;
            } else if (lum < 0.33) {
                fg = u.c2.xyz;
                band_op = u.p5.x;
            } else if (lum < 0.66) {
                fg = u.c3.xyz;
                band_op = u.p5.z;
            } else {
                fg = u.c0.xyz;
                band_op = u.p5.y;
            }
        }
        case 1u: {
            fg = rgb;
            bg = u.c1.xyz;
        }
        case 2u: {
            // Duotone (c1 = duotoneDark, c0 = duotoneLight)
            fg = mix(u.c1.xyz, u.c0.xyz, lum);
            bg = u.c1.xyz * 0.4;
        }
        case 3u: {
            // Mono (c0 = monoColor)
            fg = u.c0.xyz;
            bg = u.c1.xyz;
        }
        default: {
            fg = vec3<f32>(1.0) - rgb;
            bg = u.c1.xyz;
        }
    }
    let glyph_a = cov * clamp(band_op, 0.0, 1.0);
    let bg_op = clamp(u.c1.a, 0.0, 1.0);
    let bg_rgb = mix(rgb, bg, bg_op);
    let out_rgb = mix(bg_rgb, fg, glyph_a);
    let ascii_out = premultiply(out_rgb, sampled.a);
    let master_op = clamp(u.c0.a, 0.0, 1.0);
    if (master_op >= 0.999) {
        return ascii_out;
    }
    return mix(sample_diffuse(in_v.v_uv), ascii_out, master_op);
}
"#;
