use super::*;

/// Converts a Gregorian `(year, month, day)` date to days since 1970-01-01.
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Converts days since 1970-01-01 to exact Gregorian `(year, month 1..=12, day 1..=31)`,
/// handling exact month lengths and leap years (divisible by 4, except 100 unless 400).
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

pub(crate) fn gregorian_date_from_offset_days(days_offset: u32) -> (i64, u32, u32) {
    let epoch_2026 = days_from_civil(2026, 1, 1);
    civil_from_days(epoch_2026 + i64::from(days_offset))
}

pub(crate) fn format_numbers_text(params: &EffectParams) -> String {
    let raw_val = if params.bool_or("currentTime", false) {
        params.time
    } else if params.bool_or("randomValues", false) {
        let seed = params.float_or("seed", 1.0);
        let h = ((params.frame * 12.9898 + seed * 78.233).sin() * 43_758.547)
            .fract()
            .abs();
        let max_v = params.float_or("value", 100.0).abs().max(1.0);
        h * max_v
    } else {
        params.float_or("value", 0.0)
    };
    let decimals = params.int_or("decimalPlaces", 0).clamp(0, 6) as usize;
    // Zoidium `numbers.js:109`: 0=Number, 1=Leading Zeros, 2=TC30, 3=TC25, 4=TC24,
    // 5=Time, 6=Numerical Date, 7=Short Date, 8=Long Date, 9=Hex.
    let format_mode = params.int_or("format", 0).clamp(0, 9);
    match format_mode {
        1 => {
            // Number with leading zeroes
            let s = format!("{:.*}", decimals, raw_val.abs());
            let width = if decimals > 0 { 6 + decimals } else { 5 };
            let padded = format!("{s:0>width$}");
            if raw_val < 0.0 {
                format!("-{padded}")
            } else {
                padded
            }
        }
        2..=4 => {
            let fps = match format_mode {
                3 => 25,
                4 => 24,
                _ => 30,
            };
            format_smpte_from_seconds(raw_val.max(0.0), fps, false)
        }
        5 => {
            // HH:MM:SS
            let total = raw_val.max(0.0).floor() as u64;
            let hh = (total / 3600) % 24;
            let mm = (total / 60) % 60;
            let ss = total % 60;
            format!("{hh:02}:{mm:02}:{ss:02}")
        }
        6 => {
            // Numerical Date YYYY-MM-DD using exact Gregorian calendar arithmetic
            let days = raw_val.max(0.0).floor().min(3_650_000.0) as u32;
            let (yy, mm, dd) = gregorian_date_from_offset_days(days);
            format!("{yy:04}-{mm:02}-{dd:02}")
        }
        7 => {
            // Short date MM/DD/YY using exact Gregorian calendar arithmetic
            let days = raw_val.max(0.0).floor().min(3_650_000.0) as u32;
            let (yy, mm, dd) = gregorian_date_from_offset_days(days);
            format!("{mm:02}/{dd:02}/{:02}", yy.rem_euclid(100))
        }
        8 => {
            // Long date e.g. JAN 01, 2026 using exact Gregorian calendar arithmetic
            const MONTHS: [&str; 12] = [
                "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
            ];
            let days = raw_val.max(0.0).floor().min(3_650_000.0) as u32;
            let (yy, mm, dd) = gregorian_date_from_offset_days(days);
            let month_name = MONTHS[(mm.saturating_sub(1) as usize).min(11)];
            format!("{month_name} {dd:02}, {yy:04}")
        }
        9 => {
            // Hexadecimal
            format!("{:X}", raw_val.round().max(0.0) as u64)
        }
        _ => format!("{:.*}", decimals, raw_val),
    }
}

/// Formats an integer frame count as SMPTE timecode, applying exact SMPTE ST 12-1
/// Drop-Frame math for 29.97 DF (`fps == 30`, dropping frames 00, 01) and 59.94 DF
/// (`fps == 60`, dropping frames 00..03) at the start of every minute except minutes
/// 0, 10, 20, 30, 40, 50.
pub(crate) fn format_smpte_from_frames(total_frames: u64, fps: u32, drop_frame: bool) -> String {
    let fps_u = fps.max(1);
    let fps_64 = u64::from(fps_u);
    if drop_frame && (fps_u == 30 || fps_u == 60) {
        let drop_frames: u64 = if fps_u == 60 { 4 } else { 2 };
        let frames_per_10_min = fps_64 * 600 - drop_frames * 9;
        let frames_per_min = fps_64 * 60 - drop_frames;
        let frames_per_24h = frames_per_10_min * 144;
        let wrapped = total_frames % frames_per_24h;
        let d = wrapped / frames_per_10_min;
        let m_rem = wrapped % frames_per_10_min;
        let dropped = if m_rem >= drop_frames {
            drop_frames * 9 * d + drop_frames * ((m_rem - drop_frames) / frames_per_min)
        } else {
            drop_frames * 9 * d
        };
        let fn_adj = wrapped + dropped;
        let f = fn_adj % fps_64;
        let total_sec = fn_adj / fps_64;
        let s = total_sec % 60;
        let m = (total_sec / 60) % 60;
        let h = (total_sec / 3600) % 24;
        return format!("{h:02}:{m:02}:{s:02};{f:02}");
    }
    let f = total_frames % fps_64;
    let total_sec = total_frames / fps_64;
    let s = total_sec % 60;
    let m = (total_sec / 60) % 60;
    let h = (total_sec / 3600) % 24;
    format!("{h:02}:{m:02}:{s:02}:{f:02}")
}

pub(crate) fn format_smpte_from_seconds(sec: f32, fps: u32, drop_frame: bool) -> String {
    let fps_u = fps.max(1);
    let total_frames = (sec.max(0.0) * (fps_u as f32) + 1e-4).floor() as u64;
    format_smpte_from_frames(total_frames, fps_u, drop_frame)
}

pub(crate) fn format_timecode_text(params: &EffectParams) -> String {
    let fps = params.float_or("timeUnits", 30.0).round().clamp(1.0, 240.0) as u32;
    let start_frame = i64::from(params.int_or("startingFrame", 0));
    // Zoidium `timecode.js`: 0=Layer Source, 1=Composition, 2=Custom
    let time_source = params.int_or("timeSource", 0);
    let t_sec = if params.values.contains_key("time") {
        params.float_or("time", params.time)
    } else if time_source == 1 && params.values.contains_key("_absTime") {
        params.float_or("_absTime", params.time)
    } else {
        params.time
    };
    let raw_frames = start_frame + (t_sec * (fps as f32) + 1e-4).floor() as i64;
    let neg = raw_frames < 0;
    let total_frames = raw_frames.unsigned_abs();
    let display_fmt = params.int_or("displayFormat", 0).clamp(0, 3);
    let drop_frame = params.bool_or("dropFrame", false);
    let body = match display_fmt {
        1 => format!("{total_frames:05}"),
        2 => {
            // Feet + Frames 35mm (16 frames/ft)
            let feet = total_frames / 16;
            let rem = total_frames % 16;
            format!("{feet:04}+{rem:02}")
        }
        3 => {
            // Feet + Frames 16mm (40 frames/ft)
            let feet = total_frames / 40;
            let rem = total_frames % 40;
            format!("{feet:04}+{rem:02}")
        }
        _ => format_smpte_from_frames(total_frames, fps, drop_frame),
    };
    if neg { format!("-{body}") } else { body }
}

pub(crate) struct TextFieldRaster {
    pub(crate) x0: i32,
    pub(crate) y0: i32,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) rgba: Vec<u8>,
}

/// Single-stroke glyph segment definitions in normalized `[0, 1] x [0, 1]` cell coordinates
/// (matching Zoidium `fxgen-math.js` `GLYPHS` polyline table).
pub(crate) fn glyph_segments(ch: char) -> &'static [([f32; 2], [f32; 2])] {
    match ch.to_ascii_uppercase() {
        '0' => &[
            ([0.18, 0.08], [0.82, 0.08]),
            ([0.82, 0.08], [0.82, 0.92]),
            ([0.82, 0.92], [0.18, 0.92]),
            ([0.18, 0.92], [0.18, 0.08]),
            ([0.22, 0.78], [0.78, 0.22]),
        ],
        '1' => &[
            ([0.32, 0.22], [0.54, 0.08]),
            ([0.54, 0.08], [0.54, 0.92]),
            ([0.24, 0.92], [0.80, 0.92]),
        ],
        '2' => &[
            ([0.18, 0.22], [0.32, 0.08]),
            ([0.32, 0.08], [0.74, 0.08]),
            ([0.74, 0.08], [0.82, 0.24]),
            ([0.82, 0.24], [0.18, 0.92]),
            ([0.18, 0.92], [0.84, 0.92]),
        ],
        '3' => &[
            ([0.18, 0.14], [0.78, 0.14]),
            ([0.78, 0.14], [0.82, 0.38]),
            ([0.82, 0.38], [0.42, 0.48]),
            ([0.42, 0.48], [0.82, 0.62]),
            ([0.82, 0.62], [0.78, 0.90]),
            ([0.78, 0.90], [0.18, 0.90]),
        ],
        '4' => &[
            ([0.72, 0.92], [0.72, 0.08]),
            ([0.72, 0.08], [0.16, 0.64]),
            ([0.16, 0.64], [0.86, 0.64]),
        ],
        '5' => &[
            ([0.82, 0.08], [0.22, 0.08]),
            ([0.22, 0.08], [0.20, 0.46]),
            ([0.20, 0.46], [0.76, 0.46]),
            ([0.76, 0.46], [0.82, 0.68]),
            ([0.82, 0.68], [0.74, 0.92]),
            ([0.74, 0.92], [0.18, 0.92]),
        ],
        '6' => &[
            ([0.78, 0.12], [0.28, 0.12]),
            ([0.28, 0.12], [0.18, 0.48]),
            ([0.18, 0.48], [0.18, 0.90]),
            ([0.18, 0.90], [0.80, 0.90]),
            ([0.80, 0.90], [0.80, 0.52]),
            ([0.80, 0.52], [0.18, 0.52]),
        ],
        '7' => &[([0.16, 0.08], [0.84, 0.08]), ([0.84, 0.08], [0.38, 0.92])],
        '8' => &[
            ([0.20, 0.08], [0.80, 0.08]),
            ([0.80, 0.08], [0.80, 0.92]),
            ([0.80, 0.92], [0.20, 0.92]),
            ([0.20, 0.92], [0.20, 0.08]),
            ([0.20, 0.48], [0.80, 0.48]),
        ],
        '9' => &[
            ([0.82, 0.48], [0.20, 0.48]),
            ([0.20, 0.48], [0.20, 0.08]),
            ([0.20, 0.08], [0.82, 0.08]),
            ([0.82, 0.08], [0.82, 0.90]),
            ([0.82, 0.90], [0.26, 0.90]),
        ],
        'A' => &[
            ([0.14, 0.92], [0.50, 0.08]),
            ([0.50, 0.08], [0.86, 0.92]),
            ([0.28, 0.62], [0.72, 0.62]),
        ],
        'B' => &[
            ([0.20, 0.08], [0.20, 0.92]),
            ([0.20, 0.08], [0.74, 0.08]),
            ([0.74, 0.08], [0.80, 0.46]),
            ([0.80, 0.46], [0.20, 0.48]),
            ([0.20, 0.48], [0.82, 0.56]),
            ([0.82, 0.56], [0.76, 0.92]),
            ([0.76, 0.92], [0.20, 0.92]),
        ],
        'C' => &[
            ([0.82, 0.14], [0.24, 0.14]),
            ([0.24, 0.14], [0.18, 0.50]),
            ([0.18, 0.50], [0.24, 0.88]),
            ([0.24, 0.88], [0.82, 0.88]),
        ],
        'D' => &[
            ([0.20, 0.08], [0.20, 0.92]),
            ([0.20, 0.08], [0.68, 0.14]),
            ([0.68, 0.14], [0.84, 0.50]),
            ([0.84, 0.50], [0.68, 0.86]),
            ([0.68, 0.86], [0.20, 0.92]),
        ],
        'E' => &[
            ([0.82, 0.08], [0.20, 0.08]),
            ([0.20, 0.08], [0.20, 0.92]),
            ([0.20, 0.92], [0.82, 0.92]),
            ([0.20, 0.48], [0.70, 0.48]),
        ],
        'F' => &[
            ([0.82, 0.08], [0.20, 0.08]),
            ([0.20, 0.08], [0.20, 0.92]),
            ([0.20, 0.48], [0.70, 0.48]),
        ],
        'G' => &[
            ([0.82, 0.14], [0.24, 0.14]),
            ([0.24, 0.14], [0.18, 0.50]),
            ([0.18, 0.50], [0.24, 0.88]),
            ([0.24, 0.88], [0.82, 0.88]),
            ([0.82, 0.88], [0.82, 0.52]),
            ([0.82, 0.52], [0.52, 0.52]),
        ],
        'H' => &[
            ([0.20, 0.08], [0.20, 0.92]),
            ([0.80, 0.08], [0.80, 0.92]),
            ([0.20, 0.48], [0.80, 0.48]),
        ],
        'I' => &[
            ([0.28, 0.08], [0.72, 0.08]),
            ([0.50, 0.08], [0.50, 0.92]),
            ([0.28, 0.92], [0.72, 0.92]),
        ],
        'J' => &[
            ([0.30, 0.08], [0.82, 0.08]),
            ([0.66, 0.08], [0.66, 0.76]),
            ([0.66, 0.76], [0.46, 0.92]),
            ([0.46, 0.92], [0.20, 0.82]),
            ([0.20, 0.82], [0.18, 0.68]),
        ],
        'K' => &[
            ([0.20, 0.08], [0.20, 0.92]),
            ([0.82, 0.08], [0.20, 0.52]),
            ([0.34, 0.42], [0.84, 0.92]),
        ],
        'L' => &[([0.20, 0.08], [0.20, 0.92]), ([0.20, 0.92], [0.82, 0.92])],
        'M' => &[
            ([0.16, 0.92], [0.16, 0.08]),
            ([0.16, 0.08], [0.50, 0.56]),
            ([0.50, 0.56], [0.84, 0.08]),
            ([0.84, 0.08], [0.84, 0.92]),
        ],
        'N' => &[
            ([0.18, 0.92], [0.18, 0.08]),
            ([0.18, 0.08], [0.82, 0.92]),
            ([0.82, 0.92], [0.82, 0.08]),
        ],
        'O' => &[
            ([0.26, 0.08], [0.74, 0.08]),
            ([0.74, 0.08], [0.84, 0.24]),
            ([0.84, 0.24], [0.84, 0.76]),
            ([0.84, 0.76], [0.74, 0.92]),
            ([0.74, 0.92], [0.26, 0.92]),
            ([0.26, 0.92], [0.16, 0.76]),
            ([0.16, 0.76], [0.16, 0.24]),
            ([0.16, 0.24], [0.26, 0.08]),
        ],
        'P' => &[
            ([0.20, 0.92], [0.20, 0.08]),
            ([0.20, 0.08], [0.72, 0.08]),
            ([0.72, 0.08], [0.82, 0.24]),
            ([0.82, 0.24], [0.82, 0.38]),
            ([0.82, 0.38], [0.72, 0.52]),
            ([0.72, 0.52], [0.20, 0.52]),
        ],
        'Q' => &[
            ([0.26, 0.08], [0.74, 0.08]),
            ([0.74, 0.08], [0.84, 0.24]),
            ([0.84, 0.24], [0.84, 0.76]),
            ([0.84, 0.76], [0.74, 0.92]),
            ([0.74, 0.92], [0.26, 0.92]),
            ([0.26, 0.92], [0.16, 0.76]),
            ([0.16, 0.76], [0.16, 0.24]),
            ([0.16, 0.24], [0.26, 0.08]),
            ([0.56, 0.68], [0.86, 0.96]),
        ],
        'R' => &[
            ([0.20, 0.92], [0.20, 0.08]),
            ([0.20, 0.08], [0.72, 0.08]),
            ([0.72, 0.08], [0.82, 0.24]),
            ([0.82, 0.24], [0.82, 0.38]),
            ([0.82, 0.38], [0.72, 0.52]),
            ([0.72, 0.52], [0.20, 0.52]),
            ([0.54, 0.52], [0.84, 0.92]),
        ],
        'S' => &[
            ([0.80, 0.14], [0.28, 0.10]),
            ([0.28, 0.10], [0.18, 0.26]),
            ([0.18, 0.26], [0.24, 0.44]),
            ([0.24, 0.44], [0.76, 0.56]),
            ([0.76, 0.56], [0.82, 0.74]),
            ([0.82, 0.74], [0.70, 0.90]),
            ([0.70, 0.90], [0.18, 0.88]),
        ],
        'T' => &[([0.14, 0.08], [0.86, 0.08]), ([0.50, 0.08], [0.50, 0.92])],
        'U' => &[
            ([0.18, 0.08], [0.18, 0.76]),
            ([0.18, 0.76], [0.30, 0.92]),
            ([0.30, 0.92], [0.70, 0.92]),
            ([0.70, 0.92], [0.82, 0.76]),
            ([0.82, 0.76], [0.82, 0.08]),
        ],
        'V' => &[([0.14, 0.08], [0.50, 0.92]), ([0.50, 0.92], [0.86, 0.08])],
        'W' => &[
            ([0.12, 0.08], [0.30, 0.92]),
            ([0.30, 0.92], [0.50, 0.44]),
            ([0.50, 0.44], [0.70, 0.92]),
            ([0.70, 0.92], [0.88, 0.08]),
        ],
        'X' => &[([0.16, 0.08], [0.84, 0.92]), ([0.84, 0.08], [0.16, 0.92])],
        'Y' => &[
            ([0.16, 0.08], [0.50, 0.50]),
            ([0.84, 0.08], [0.50, 0.50]),
            ([0.50, 0.50], [0.50, 0.92]),
        ],
        'Z' => &[
            ([0.16, 0.08], [0.84, 0.08]),
            ([0.84, 0.08], [0.16, 0.92]),
            ([0.16, 0.92], [0.84, 0.92]),
        ],
        ':' => &[([0.48, 0.28], [0.52, 0.34]), ([0.48, 0.70], [0.52, 0.76])],
        ';' => &[([0.48, 0.28], [0.52, 0.34]), ([0.52, 0.70], [0.42, 0.88])],
        '.' => &[([0.48, 0.84], [0.52, 0.90])],
        ',' => &[([0.52, 0.78], [0.42, 0.94])],
        '-' => &[([0.20, 0.50], [0.80, 0.50])],
        '+' => &[([0.20, 0.50], [0.80, 0.50]), ([0.50, 0.22], [0.50, 0.78])],
        '/' => &[([0.22, 0.92], [0.78, 0.08])],
        '\'' => &[([0.50, 0.10], [0.46, 0.30])],
        _ => &[],
    }
}

pub(crate) fn seg_dist_2d(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let ex = bx - ax;
    let ey = by - ay;
    let l2 = ex * ex + ey * ey;
    if l2 < 1e-8 {
        return (px - ax).hypot(py - ay);
    }
    let t = (((px - ax) * ex + (py - ay) * ey) / l2).clamp(0.0, 1.0);
    (px - (ax + ex * t)).hypot(py - (ay + ey * t))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn rasterize_text_field_coverage(
    text: &str,
    anchor_x: f32,
    anchor_y: f32,
    size: f32,
    tracking: f32,
    proportional: bool,
    vertical: bool,
    alignment: i32,
    stroke_w: f32,
    frame_w: u32,
    frame_h: u32,
) -> Option<TextFieldRaster> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let char_h = size.max(6.0);
    let base_w = char_h * 0.62;
    let stroke_r = (char_h * 0.065).max(0.8);
    let ring_r = stroke_r + stroke_w.max(0.0);
    let pad = (ring_r + 2.0).ceil();

    let mut segs: Vec<[f32; 4]> = Vec::new();
    let mut advances: Vec<f32> = Vec::with_capacity(chars.len());
    for &ch in &chars {
        let adv = if proportional && matches!(ch, ':' | ';' | '.' | ',' | '\'' | '1' | 'I' | 'i') {
            base_w * 0.55
        } else {
            base_w
        };
        advances.push(adv + tracking);
    }

    let total_span: f32 = if vertical {
        (chars.len() as f32) * (char_h * 1.15 + tracking)
    } else {
        advances.iter().sum::<f32>()
    };
    let start_offset = match alignment {
        0 => 0.0,
        2 => -total_span,
        _ => -total_span * 0.5,
    };

    let mut cursor = start_offset;
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for (idx, &ch) in chars.iter().enumerate() {
        let cell_w = base_w;
        let (ox, oy) = if vertical {
            (anchor_x - cell_w * 0.5, anchor_y + cursor)
        } else {
            (anchor_x + cursor, anchor_y - char_h * 0.5)
        };
        for &(a, b) in glyph_segments(ch) {
            let ax = ox + a[0] * cell_w;
            let ay = oy + a[1] * char_h;
            let bx = ox + b[0] * cell_w;
            let by = oy + b[1] * char_h;
            min_x = min_x.min(ax).min(bx);
            min_y = min_y.min(ay).min(by);
            max_x = max_x.max(ax).max(bx);
            max_y = max_y.max(ay).max(by);
            segs.push([ax, ay, bx, by]);
        }
        cursor += if vertical {
            char_h * 1.15 + tracking
        } else {
            advances[idx]
        };
    }

    if segs.is_empty() || !min_x.is_finite() {
        return None;
    }

    let x0 = ((min_x - pad).floor() as i32).clamp(0, frame_w as i32);
    let y0 = ((min_y - pad).floor() as i32).clamp(0, frame_h as i32);
    let x1 = ((max_x + pad).ceil() as i32).clamp(0, frame_w as i32);
    let y1 = ((max_y + pad).ceil() as i32).clamp(0, frame_h as i32);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let w = (x1 - x0) as u32;
    let h = (y1 - y0) as u32;
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];

    for py in 0..h {
        let fy = (y0 as f32) + (py as f32) + 0.5;
        for px in 0..w {
            let fx = (x0 as f32) + (px as f32) + 0.5;
            let mut best = f32::INFINITY;
            for s in &segs {
                let d = seg_dist_2d(fx, fy, s[0], s[1], s[2], s[3]);
                if d < best {
                    best = d;
                }
            }
            let fill_cov = (stroke_r - best + 0.5).clamp(0.0, 1.0);
            let outer_cov = if stroke_w > 1e-3 {
                (ring_r - best + 0.5).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let stroke_ring = (outer_cov - fill_cov).clamp(0.0, 1.0);
            let off = ((py as usize) * (w as usize) + (px as usize)) * 4;
            rgba[off] = (fill_cov * 255.0).round() as u8;
            rgba[off + 1] = (stroke_ring * 255.0).round() as u8;
            rgba[off + 2] = 0;
            rgba[off + 3] = 255;
        }
    }

    Some(TextFieldRaster { x0, y0, w, h, rgba })
}

impl EffectRegistry {
    /// CPU single-stroke glyph rasterizer + GPU composite for `numbers` and `timecode`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_text_field(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        is_timecode: bool,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        let effect_key = if is_timecode { "timecode" } else { "numbers" };
        let canonical = self.ensure_pipeline(device, effect_key, false)?;

        let text = if is_timecode {
            format_timecode_text(params)
        } else {
            format_numbers_text(params)
        };

        let pos = if is_timecode {
            if params.values.contains_key("textPosition") {
                params.vec2_or("textPosition", [0.5, 0.9])
            } else {
                params.vec2_or("position", [0.5, 0.9])
            }
        } else {
            params.vec2_or("position", [0.5, 0.5])
        };
        let raw_size = if is_timecode {
            if params.values.contains_key("textSize") {
                params.float_or("textSize", 36.0)
            } else {
                params.float_or("size", 36.0)
            }
        } else {
            params.float_or("size", 40.0)
        };
        // Scale timecode/numbers glyph size proportionally to render height (1080p reference)
        // so 320x180, 640x360, and 1920x1080 renders match consistently.
        let height_scale = ((height as f32) / 1080.0).max(0.1);
        let size = if is_timecode {
            (raw_size * height_scale).clamp(6.0, 400.0)
        } else {
            raw_size.clamp(6.0, 400.0)
        };
        let tracking = params.float_or("tracking", 0.0);
        let proportional = params.bool_or("proportionalSpacing", false);
        let vertical = !is_timecode && params.int_or("direction", 0) != 0;
        let alignment = if is_timecode {
            1
        } else {
            params.int_or("alignment", 1).clamp(0, 2)
        };
        let stroke_w = if is_timecode {
            0.0
        } else {
            params.float_or("strokeWidth", 1.5).clamp(0.0, 32.0)
        };
        let display_opts = if is_timecode {
            0u32
        } else {
            params.int_or("displayOptions", 0).clamp(0, 3) as u32
        };

        let mut fill_col = if is_timecode {
            params.vec4_or("textColor", [1.0, 1.0, 1.0, 1.0])
        } else {
            params.vec4_or("fillColor", [1.0, 1.0, 1.0, 1.0])
        };
        let tc_opacity = if is_timecode && params.values.contains_key("opacity") {
            let op_raw = params.float_or("opacity", 100.0);
            if op_raw > 1.0 {
                (op_raw / 100.0).clamp(0.0, 1.0)
            } else {
                op_raw.clamp(0.0, 1.0)
            }
        } else {
            1.0
        };
        fill_col[3] = (fill_col[3] * tc_opacity).clamp(0.0, 1.0);
        let stroke_col = params.vec4_or("strokeColor", [0.0, 0.0, 0.0, 1.0]);
        let box_on = is_timecode && params.bool_or("showBox", true);
        let box_rgb = params.vec3_or("boxColor", [0.0, 0.0, 0.0]);
        let box_op_raw = params.float_or("boxOpacity", 100.0);
        let box_op = if box_op_raw > 1.0 {
            (box_op_raw / 100.0).clamp(0.0, 1.0)
        } else {
            box_op_raw.clamp(0.0, 1.0)
        } * tc_opacity;
        let comp_orig = if is_timecode && params.values.contains_key("renderOnOriginal") {
            params.bool_or("renderOnOriginal", true)
        } else if params.values.contains_key("compositeOnOriginal") {
            params.bool_or("compositeOnOriginal", true)
        } else {
            params.bool_or("compositeOriginal", true)
        };

        let raster = rasterize_text_field_coverage(
            &text,
            pos[0] * (width as f32),
            pos[1] * (height as f32),
            size,
            tracking,
            proportional,
            vertical,
            alignment,
            stroke_w,
            width,
            height,
        );

        let mut u = EffectUniforms::from_params(params);
        u.mode = display_opts;
        u.c0 = fill_col;
        u.c1 = stroke_col;
        u.c2 = [box_rgb[0], box_rgb[1], box_rgb[2], box_op];

        let mut owned_tex: Option<wgpu::Texture> = None;
        let mut tex_view: Option<wgpu::TextureView> = None;
        let mut has_tex = false;

        if let Some(r) = raster {
            u.p0 = [r.x0 as f32, r.y0 as f32, r.w as f32, r.h as f32];
            let pad = (size * 0.2).max(4.0);
            u.p1 = [
                (r.x0 as f32) - pad,
                (r.x0 as f32) + (r.w as f32) + pad,
                (r.y0 as f32) - pad * 0.6,
                (r.y0 as f32) + (r.h as f32) + pad * 0.6,
            ];
            let tex = upload_rgba8_texture(device, queue, "zc-textfield-cov", r.w, r.h, &r.rgba);
            tex_view = Some(tex.create_view(&wgpu::TextureViewDescriptor::default()));
            owned_tex = Some(tex);
            has_tex = true;
        }

        u.flags =
            u32::from(comp_orig) | (u32::from(box_on && has_tex) << 1) | (u32::from(has_tex) << 2);
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u,
            targets.input,
            targets.output,
            tex_view.as_ref(),
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        let _ = owned_tex;
        Ok(())
    }
}
