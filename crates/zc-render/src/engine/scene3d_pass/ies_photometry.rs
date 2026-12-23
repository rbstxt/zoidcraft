use super::*;

/// Parsed LM-63 Type C photometry. Candela rows are horizontal C-planes, each
/// containing every vertical angle (`candela[h * vertical.len() + v]`).
pub(crate) struct ParsedIes {
    pub(crate) vertical: Vec<f32>,
    pub(crate) horizontal: Vec<f32>,
    pub(crate) candela: Vec<f32>,
    pub(crate) peak: f32,
}

/// Parses an ANSI/IESNA LM-63 Type C file with `TILT=NONE`, matching Zoidium
/// `plugins/trapcode-suite/lights-c4d.js:parseIES`.
pub(crate) fn parse_ies_lm63(text: &str) -> Option<ParsedIes> {
    if text.len() > 2_000_000 {
        return None;
    }
    let mut data_start = None;
    let mut offset = 0usize;
    for line in text.split_inclusive(['\n', '\r']) {
        let trimmed = line.trim_start();
        let upper = trimmed.to_ascii_uppercase();
        if upper.starts_with("TILT=") {
            let value = trimmed[5..].trim().trim_end_matches(['\r', '\n']);
            if !value.eq_ignore_ascii_case("NONE") {
                return None;
            }
            data_start = Some(offset + line.len());
            break;
        }
        offset += line.len();
    }
    let data_start = data_start?;
    let values: Vec<f32> = text[data_start..]
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|token| !token.is_empty())
        .map(str::parse::<f32>)
        .collect::<Result<_, _>>()
        .ok()?;
    if values.iter().any(|v| !v.is_finite()) || values.len() < 13 {
        return None;
    }
    let nv = values[3];
    let nh = values[4];
    if values[5] != 1.0
        || nv.fract() != 0.0
        || nh.fract() != 0.0
        || nv < 2.0
        || nh < 1.0
        || nv > 1024.0
        || nh > 1024.0
        || nv * nh > 65_536.0
        || values[2] <= 0.0
    {
        return None;
    }
    let nv = nv as usize;
    let nh = nh as usize;
    let needed = 13 + nv + nh + nv * nh;
    if values.len() < needed {
        return None;
    }
    let vertical = values[13..13 + nv].to_vec();
    let horizontal = values[13 + nv..13 + nv + nh].to_vec();
    let ordered = |a: &[f32], limit: f32| {
        a.iter()
            .enumerate()
            .all(|(i, &n)| (0.0..=limit).contains(&n) && (i == 0 || n > a[i - 1]))
    };
    if !ordered(&vertical, 180.0) || !ordered(&horizontal, 360.0) || horizontal[0] != 0.0 {
        return None;
    }
    let multiplier = values[2];
    let candela: Vec<f32> = values[13 + nv + nh..needed]
        .iter()
        .map(|v| v * multiplier)
        .collect();
    if candela.iter().any(|v| *v < 0.0) {
        return None;
    }
    let peak = candela.iter().copied().fold(0.0_f32, f32::max);
    (peak > 0.0).then_some(ParsedIes {
        vertical,
        horizontal,
        candela,
        peak,
    })
}

/// Bilinear normalized candela sample, including LM-63 horizontal symmetry folding,
/// matching Zoidium `sampleIES`.
pub(crate) fn sample_ies_lm63(profile: &ParsedIes, vertical: f32, horizontal: f32) -> f32 {
    let v = &profile.vertical;
    let h = &profile.horizontal;
    if vertical < v[0] || vertical > v[v.len() - 1] {
        return 0.0;
    }
    let mut horizontal = horizontal.rem_euclid(360.0);
    let last = h[h.len() - 1];
    if h.len() == 1 {
        horizontal = 0.0;
    } else if last <= 90.0 {
        horizontal = horizontal.rem_euclid(180.0);
        if horizontal > 90.0 {
            horizontal = 180.0 - horizontal;
        }
    } else if last <= 180.0 && horizontal > 180.0 {
        horizontal = 360.0 - horizontal;
    }

    fn bracket(a: &[f32], n: f32) -> (usize, f32) {
        let mut i = 0usize;
        while i + 1 < a.len().saturating_sub(1) && a[i + 1] < n {
            i += 1;
        }
        if a.len() == 1 {
            return (0, 0.0);
        }
        let denom = a[i + 1] - a[i];
        let f = if denom.abs() > 1e-6 {
            ((n - a[i]) / denom).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (i, f)
    }

    let (vi, vf) = bracket(v, vertical);
    let (hi, hf) = bracket(h, horizontal);
    let j = (hi + 1).min(h.len() - 1);
    let k = (vi + 1).min(v.len() - 1);
    let stride = v.len();
    let a = profile.candela[hi * stride + vi] * (1.0 - vf) + profile.candela[hi * stride + k] * vf;
    let b = profile.candela[j * stride + vi] * (1.0 - vf) + profile.candela[j * stride + k] * vf;
    ((a * (1.0 - hf) + b * hf) / profile.peak).clamp(0.0, 1.0)
}

pub(crate) fn ies_profile_from_parsed(parsed: &ParsedIes) -> crate::scene3d::IesProfile {
    crate::scene3d::IesProfile::from_sample_fn(|v, h| sample_ies_lm63(parsed, v, h))
}

pub(crate) fn ies_preset_profile(name: &str) -> crate::scene3d::IesProfile {
    let lower = name.trim().to_ascii_lowercase();
    if lower == "uniform" {
        return crate::scene3d::IesProfile::from_sample_fn(|_, _| 1.0);
    }
    if lower == "wall wash" || lower.contains("wall") || lower.contains("wash") {
        return crate::scene3d::IesProfile::from_sample_fn(|v, h| {
            let vertical = ((v - 55.0).to_radians().cos()).max(0.0).powi(12);
            let horizontal = (h.to_radians().cos()).max(0.0).powi(4);
            vertical * horizontal
        });
    }
    // Compatibility presets from the earlier six-band implementation. They are
    // shaped analytically here rather than collapsed into horizontal averages.
    if lower.contains("narrow") || lower.contains("pin") || lower == "1" {
        return crate::scene3d::IesProfile::from_sample_fn(|v, _| {
            if v > 90.0 {
                0.0
            } else {
                v.to_radians().cos().powi(24)
            }
        });
    }
    if lower.contains("wide") || lower.contains("flood") || lower == "2" {
        return crate::scene3d::IesProfile::from_sample_fn(|v, _| {
            if v > 90.0 {
                0.0
            } else {
                v.to_radians().cos().powi(2)
            }
        });
    }
    if lower.contains("ring")
        || lower.contains("scallop")
        || lower.contains("double")
        || lower == "4"
    {
        return crate::scene3d::IesProfile::from_sample_fn(|v, _| {
            let ring = (1.0 - ((v - 42.0) / 18.0).powi(2)).max(0.0);
            if v > 90.0 {
                0.0
            } else {
                ring.max(v.to_radians().cos().powi(10) * 0.35)
            }
        });
    }
    if lower.contains("diffuse") || lower.contains("soft") || lower == "5" {
        return crate::scene3d::IesProfile::from_sample_fn(|v, _| {
            if v > 90.0 {
                0.0
            } else {
                v.to_radians().cos().powi(1)
            }
        });
    }
    // Zoidium's default "Downlight" preset.
    crate::scene3d::IesProfile::from_sample_fn(|v, _| {
        if v > 90.0 {
            0.0
        } else {
            v.to_radians().cos().powi(12)
        }
    })
}

pub(crate) fn ies_reference_source_bytes<'a>(
    env: &EvalEnv<'a>,
    reference: &str,
) -> Option<std::borrow::Cow<'a, [u8]>> {
    let trimmed = reference.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("TILT=") || trimmed.contains("IESNA") {
        return Some(std::borrow::Cow::Owned(trimmed.as_bytes().to_vec()));
    }
    let asset_rec = env.project.assets.get(trimmed).or_else(|| {
        env.project.assets.values().find(|rec| {
            rec.filename.eq_ignore_ascii_case(trimmed)
                || rec
                    .url
                    .as_deref()
                    .is_some_and(|u| u.eq_ignore_ascii_case(trimmed))
        })
    })?;
    if let Some(bytes) = asset_rec.bytes.as_deref() {
        return Some(std::borrow::Cow::Borrowed(bytes));
    }
    #[cfg(not(target_arch = "wasm32"))]
    if asset_rec.bytes.is_none()
        && let Some(url) = asset_rec.url.as_deref()
    {
        let disk_path = url.strip_prefix("file://").unwrap_or(url);
        if !disk_path.starts_with("http://")
            && !disk_path.starts_with("https://")
            && let Ok(meta) = std::fs::metadata(disk_path)
            && meta.is_file()
            && meta.len() > 0
            && meta.len() <= 2 * 1024 * 1024
            && let Ok(bytes) = std::fs::read(disk_path)
        {
            return Some(std::borrow::Cow::Owned(bytes));
        }
    }
    None
}

pub(crate) fn ies_cache_key(kind: &str, source: &[u8]) -> [u8; 32] {
    let mut bytes = Vec::with_capacity(kind.len() + 1 + source.len());
    bytes.extend_from_slice(kind.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(source);
    zc_project::sha256_bytes(&bytes)
}

pub(crate) fn cached_ies_profile(
    cache: &mut HashMap<[u8; 32], Arc<crate::scene3d::IesProfile>>,
    key: [u8; 32],
    build: impl FnOnce() -> crate::scene3d::IesProfile,
) -> Arc<crate::scene3d::IesProfile> {
    if let Some(profile) = cache.get(&key) {
        return profile.clone();
    }
    const MAX_CACHED_IES_PROFILES: usize = 32;
    if cache.len() >= MAX_CACHED_IES_PROFILES
        && let Some(oldest) = cache.keys().next().copied()
    {
        cache.remove(&oldest);
    }
    let profile = Arc::new(build());
    cache.insert(key, profile.clone());
    profile
}

/// Resolves the two-dimensional photometric profile used by an IES light.
/// `iesData` is the authoritative stored LM-63 payload; `iesProfile` selects
/// a preset or names the loaded file. Parsing and resampling are cached by the
/// exact source bytes (or by preset name), since one light otherwise rebuilt
/// the whole angular atlas on every frame.
pub(crate) fn resolve_ies_profile(
    cache: &mut HashMap<[u8; 32], Arc<crate::scene3d::IesProfile>>,
    obj: &Object3D,
    env: &EvalEnv<'_>,
) -> Arc<crate::scene3d::IesProfile> {
    let name = eval_obj_str(obj, &["iesProfile", "iesPreset", "profile"], env)
        .unwrap_or_else(|| "Downlight".to_owned());
    let preset_key = name.trim().to_ascii_lowercase();
    let builtin = matches!(preset_key.as_str(), "uniform" | "downlight" | "wall wash");
    if !builtin && let Some(raw) = eval_obj_str(obj, &["iesData"], env) {
        let key = ies_cache_key("lm63", raw.trim().as_bytes());
        if let Some(profile) = cache.get(&key) {
            return profile.clone();
        }
        if let Some(parsed) = parse_ies_lm63(raw.trim()) {
            return cached_ies_profile(cache, key, || ies_profile_from_parsed(&parsed));
        }
    }
    for keys in [
        &["iesAsset", "iesFile", "photometricProfile"][..],
        &["iesProfile", "iesPreset", "profile"][..],
    ] {
        if let Some(reference) = eval_obj_str(obj, keys, env)
            && let Some(source) = ies_reference_source_bytes(env, &reference)
        {
            let key = ies_cache_key("lm63", &source);
            if let Some(profile) = cache.get(&key) {
                return profile.clone();
            }
            if let Ok(text) = std::str::from_utf8(&source)
                && let Some(parsed) = parse_ies_lm63(text)
            {
                return cached_ies_profile(cache, key, || ies_profile_from_parsed(&parsed));
            }
        }
    }
    let key = ies_cache_key("preset", preset_key.as_bytes());
    cached_ies_profile(cache, key, || ies_preset_profile(&name))
}
