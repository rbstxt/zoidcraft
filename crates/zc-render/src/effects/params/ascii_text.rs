use super::*;

/// 5x7 bitmap (7 rows of 5-bit MSB-left patterns `0..31`) for ASCII `customChars`.
pub(crate) fn ascii_char_bitmap_5x7(ch: char) -> [u8; 7] {
    match ch {
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        ',' => [0, 0, 0, 0, 12, 4, 8],
        ':' => [0, 12, 12, 0, 12, 12, 0],
        ';' => [0, 12, 12, 0, 12, 4, 8],
        '\'' | '`' => [4, 4, 0, 0, 0, 0, 0],
        '"' => [10, 10, 0, 0, 0, 0, 0],
        '-' => [0, 0, 0, 14, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 31],
        '=' => [0, 0, 31, 0, 31, 0, 0],
        '+' => [0, 4, 4, 31, 4, 4, 0],
        '*' => [0, 21, 14, 31, 14, 21, 0],
        '/' => [1, 2, 4, 4, 8, 16, 0],
        '\\' => [16, 8, 4, 4, 2, 1, 0],
        '|' => [4, 4, 4, 4, 4, 4, 4],
        '!' => [4, 4, 4, 4, 4, 0, 4],
        '?' => [14, 17, 1, 6, 4, 0, 4],
        '~' => [0, 8, 21, 2, 0, 0, 0],
        '^' => [4, 10, 17, 0, 0, 0, 0],
        '<' => [2, 4, 8, 16, 8, 4, 2],
        '>' => [8, 4, 2, 1, 2, 4, 8],
        '(' => [2, 4, 8, 8, 8, 4, 2],
        ')' => [8, 4, 2, 2, 2, 4, 8],
        '[' => [14, 8, 8, 8, 8, 8, 14],
        ']' => [14, 2, 2, 2, 2, 2, 14],
        '{' => [6, 8, 8, 16, 8, 8, 6],
        '}' => [12, 2, 2, 1, 2, 2, 12],
        '#' => [10, 31, 10, 10, 31, 10, 10],
        '%' => [25, 26, 4, 4, 11, 19, 0],
        '$' => [4, 15, 20, 14, 5, 30, 4],
        '&' => [12, 18, 20, 8, 21, 18, 13],
        '@' => [14, 17, 23, 21, 23, 16, 14],
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 6, 8, 16, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [14, 16, 30, 17, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        'A' | 'a' => [14, 17, 17, 31, 17, 17, 17],
        'B' | 'b' => [30, 17, 17, 30, 17, 17, 30],
        'C' | 'c' => [14, 17, 16, 16, 16, 17, 14],
        'D' | 'd' => [30, 17, 17, 17, 17, 17, 30],
        'E' | 'e' => [31, 16, 16, 30, 16, 16, 31],
        'F' | 'f' => [31, 16, 16, 30, 16, 16, 16],
        'G' | 'g' => [14, 17, 16, 23, 17, 17, 15],
        'H' | 'h' => [17, 17, 17, 31, 17, 17, 17],
        'I' | 'i' => [14, 4, 4, 4, 4, 4, 14],
        'J' | 'j' => [7, 2, 2, 2, 18, 18, 12],
        'K' | 'k' => [17, 18, 20, 24, 20, 18, 17],
        'L' | 'l' => [16, 16, 16, 16, 16, 16, 31],
        'M' | 'm' => [17, 27, 21, 21, 17, 17, 17],
        'N' | 'n' => [17, 25, 21, 19, 17, 17, 17],
        'O' | 'o' => [14, 17, 17, 17, 17, 17, 14],
        'P' | 'p' => [30, 17, 17, 30, 16, 16, 16],
        'Q' | 'q' => [14, 17, 17, 17, 21, 18, 13],
        'R' | 'r' => [30, 17, 17, 30, 20, 18, 17],
        'S' | 's' => [15, 16, 16, 14, 1, 1, 30],
        'T' | 't' => [31, 4, 4, 4, 4, 4, 4],
        'U' | 'u' => [17, 17, 17, 17, 17, 17, 14],
        'V' | 'v' => [17, 17, 17, 17, 17, 10, 4],
        'W' | 'w' => [17, 17, 17, 21, 21, 27, 17],
        'X' | 'x' => [17, 17, 10, 4, 10, 17, 17],
        'Y' | 'y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' | 'z' => [31, 1, 2, 4, 8, 16, 31],
        '\u{2591}' => [21, 0, 21, 0, 21, 0, 21],
        '\u{2592}' => [21, 10, 21, 10, 21, 10, 21],
        '\u{2593}' => [31, 21, 31, 21, 31, 21, 31],
        '\u{2588}' => [31, 31, 31, 31, 31, 31, 31],
        _ => [14, 17, 21, 21, 21, 17, 14],
    }
}

pub(super) fn pack_ascii_glyph_slots(chars: [char; 8]) -> ([f32; 4], [f32; 4], [f32; 4], [f32; 4]) {
    let mut packed = [(0.0_f32, 0.0_f32); 8];
    for (band, slot) in packed.iter_mut().enumerate() {
        let rows = ascii_char_bitmap_5x7(chars[band]);
        let lo = u32::from(rows[0] & 31)
            | (u32::from(rows[1] & 31) << 5)
            | (u32::from(rows[2] & 31) << 10)
            | (u32::from(rows[3] & 31) << 15);
        let hi = u32::from(rows[4] & 31)
            | (u32::from(rows[5] & 31) << 5)
            | (u32::from(rows[6] & 31) << 10);
        *slot = (lo as f32, hi as f32);
    }
    (
        [packed[0].0, packed[0].1, packed[1].0, packed[1].1],
        [packed[2].0, packed[2].1, packed[3].0, packed[3].1],
        [packed[4].0, packed[4].1, packed[5].0, packed[5].1],
        [packed[6].0, packed[6].1, packed[7].0, packed[7].1],
    )
}

pub(super) fn ascii_fill_char(params: &EffectParams, key: &str, default: char) -> char {
    params
        .string(key)
        .and_then(|text| text.chars().next())
        .unwrap_or(default)
}

/// Packs Standard charset band fills in shader slot order alpha, black, grey, white.
pub(crate) fn pack_ascii_standard_band_lut(
    params: &EffectParams,
) -> ([f32; 4], [f32; 4], [f32; 4], [f32; 4]) {
    pack_ascii_glyph_slots([
        ascii_fill_char(params, "alphaFill", ' '),
        ascii_fill_char(params, "blackFill", '@'),
        ascii_fill_char(params, "greyFill", '+'),
        ascii_fill_char(params, "whiteFill", '#'),
        ' ',
        ' ',
        ' ',
        ' ',
    ])
}

/// Packs up to 8 luminance-ramp 5x7 glyph bitmaps from `custom_chars` into `(p6, p7, m0, m1)`.
/// Each band uses two exact-integer `f32`s: `lo` (rows 0..3, 20 bits) and `hi` (rows 4..6, 15 bits).
pub(crate) fn pack_ascii_custom_ramp_lut(
    custom_chars: &str,
) -> ([f32; 4], [f32; 4], [f32; 4], [f32; 4]) {
    let chars: Vec<char> = if custom_chars.is_empty() {
        " .:-=+*#%@".chars().collect()
    } else {
        custom_chars.chars().collect()
    };
    let n = chars.len();
    let mut slots = [' '; 8];
    for (band, slot) in slots.iter_mut().enumerate() {
        let idx = if n <= 1 { 0 } else { (band * (n - 1)) / 7 };
        *slot = chars[idx];
    }
    pack_ascii_glyph_slots(slots)
}

/// FNV-1a 64-bit hash for deterministic custom WGSL shader pipeline caching.
#[must_use]
pub fn fnv1a_hash64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
