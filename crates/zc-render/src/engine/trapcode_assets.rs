use super::*;

/// RGBA pixels of a layer image reduced to the reference Trapcode sampling size.
pub(super) struct TrapcodeImageSample {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

/// Deterministic fractional hash shared by Form and Plexus rejection sampling.
#[allow(clippy::inconsistent_digit_grouping, clippy::excessive_precision)]
pub(super) fn trapcode_rand(seed: f32) -> f32 {
    ((seed * 12.9898).sin() * 43_758.5453).abs() % 1.0
}

/// Decodes an image asset like Zoidium `sampleImageAsset`: width and height are
/// independently capped at `max_size`, matching the reference canvas resample.
pub(super) fn decode_trapcode_image_sample(
    project: &Project,
    asset_id: &str,
    max_size: usize,
) -> Option<TrapcodeImageSample> {
    let rec = project.assets.get(asset_id)?;
    let bytes = rec.bytes.as_deref()?;
    let decoded = image::load_from_memory(bytes).ok()?.to_rgba8();
    let width = (decoded.width() as usize).min(max_size).max(1) as u32;
    let height = (decoded.height() as usize).min(max_size).max(1) as u32;
    let sampled = if decoded.width() == width && decoded.height() == height {
        decoded
    } else {
        image::imageops::resize(
            &decoded,
            width,
            height,
            image::imageops::FilterType::Triangle,
        )
    };
    Some(TrapcodeImageSample {
        width: width as usize,
        height: height as usize,
        data: sampled.into_raw(),
    })
}

/// Rejection-samples opaque pixels with the exact deterministic attempt order
/// used by Plexus image geometry and Form text/mask geometry. The red channel
/// becomes normalized depth in Z.
pub(super) fn sample_trapcode_image_positions(
    count: usize,
    size: [f32; 3],
    sample: &TrapcodeImageSample,
) -> Vec<Vec3> {
    let mut points = Vec::with_capacity(count);
    let mut attempts = 0usize;
    while points.len() < count && attempts < count.saturating_mul(20) {
        attempts += 1;
        let xr = trapcode_rand((points.len() * 3 + attempts) as f32);
        let yr = trapcode_rand((points.len() * 7 + attempts) as f32);
        let x = (xr * sample.width as f32).floor() as usize;
        let y = (yr * sample.height as f32).floor() as usize;
        if x >= sample.width || y >= sample.height {
            continue;
        }
        let index = (y * sample.width + x) * 4;
        if sample.data.get(index + 3).copied().unwrap_or(0) > 20 {
            let depth = f32::from(sample.data[index]) / 255.0;
            points.push(Vec3::new(
                (x as f32 / sample.width as f32 - 0.5) * size[0],
                (0.5 - y as f32 / sample.height as f32) * size[1],
                (depth - 0.5) * size[2],
            ));
        }
    }
    points
}

fn parse_obj_positions(text: &str) -> Option<Vec<Vec3>> {
    if text.len() > 16 * 1024 * 1024 {
        return None;
    }
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if parts.next() != Some("v") {
            continue;
        }
        let x = parts.next().and_then(|v| v.parse::<f32>().ok());
        let y = parts.next().and_then(|v| v.parse::<f32>().ok());
        let z = parts.next().and_then(|v| v.parse::<f32>().ok());
        if let (Some(x), Some(y), Some(z)) = (x, y, z)
            && x.is_finite()
            && y.is_finite()
            && z.is_finite()
        {
            out.push(Vec3::new(x, y, z));
            if out.len() > 500_000 {
                return None;
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

fn find_json_position_array(
    value: &serde_json::Value,
    depth: u8,
) -> Option<&Vec<serde_json::Value>> {
    if let Some(array) = value
        .get("attributes")
        .and_then(|attributes| attributes.get("position"))
        .and_then(|position| position.get("array"))
        .and_then(serde_json::Value::as_array)
    {
        return Some(array);
    }
    if depth == 0 {
        return None;
    }
    match value {
        serde_json::Value::Object(map) => map
            .values()
            .find_map(|child| find_json_position_array(child, depth - 1)),
        serde_json::Value::Array(items) => items
            .iter()
            .find_map(|child| find_json_position_array(child, depth - 1)),
        _ => None,
    }
}

fn parse_json_positions(text: &str) -> Option<Vec<Vec3>> {
    if text.len() > 16 * 1024 * 1024 {
        return None;
    }
    let json = serde_json::from_str::<serde_json::Value>(text).ok()?;
    let array = find_json_position_array(&json, 5)?;
    if array.len() / 3 > 500_000 {
        return None;
    }
    let mut out = Vec::with_capacity(array.len() / 3);
    for triple in array.as_chunks::<3>().0 {
        let (Some(x), Some(y), Some(z)) =
            (triple[0].as_f64(), triple[1].as_f64(), triple[2].as_f64())
        else {
            continue;
        };
        let (x, y, z) = (x as f32, y as f32, z as f32);
        if x.is_finite() && y.is_finite() && z.is_finite() {
            out.push(Vec3::new(x, y, z));
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Reads vertex positions from a geometry asset. OBJ text uses the bounded
/// minimal vertex parser; three.js BufferGeometry JSON uses its position array.
pub(super) fn load_trapcode_geometry_positions(
    project: &Project,
    asset_id: &str,
) -> Option<Vec<Vec3>> {
    let rec = project.assets.get(asset_id)?;
    let bytes = rec.bytes.as_deref()?;
    let text = std::str::from_utf8(bytes).ok()?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        parse_json_positions(text).or_else(|| parse_obj_positions(text))
    } else {
        parse_obj_positions(text)
    }
}
