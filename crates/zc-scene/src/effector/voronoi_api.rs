use super::*;

/// Evaluates Zoidium Voronoi Fracture (`effector-fracture.js:557-921`) with `effectorHash01`,
/// 4 site distributions, anisotropic `cell_scale` metric, `closed` cap toggle, and full
/// `applyFragmentMotion` (distance, scatter, shrink offset, Rodrigues spin, explicit direction &
/// XYZ rotation, fragment scale, quadratic gravity, randomness, and 6-type Field).
#[must_use]
pub fn apply_voronoi_fracture_with_params(
    mesh: &MeshData,
    params: &VoronoiFractureParams,
    shared_bounds: Option<Aabb3>,
    deformer_frame: Option<&DeformerFrame>,
) -> MeshData {
    let stage = build_voronoi_fracture_stage(mesh, params);
    apply_voronoi_fragment_motion(&stage, params, shared_bounds, deformer_frame)
}

/// Parses 1-based Voronoi character selection ranges matching Zoidium
/// `plugins/scene-plus/effector-fracture-characters.js` (`parseCharacterSelection` +
/// `matchesCharacter`).
///
/// - Empty or whitespace-only `spec` selects all characters (`vec![true; total_chars]`), even when
///   `invert` is `true` (matching Zoidium's `if (selection.all) return true;`).
/// - Comma-separated tokens accept single 1-based integers (`"5"`) or inclusive ranges (`"1-3"`).
/// - Any malformed token (non-numeric, `0`, `end < start`, empty segment) invalidates the entire
///   selection and returns `vec![false; total_chars]`.
/// - Valid non-empty selections return a boolean mask of length `total_chars`, optionally inverted.
#[must_use]
pub fn parse_character_ranges(spec: &str, total_chars: usize, invert: bool) -> Vec<bool> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return vec![true; total_chars];
    }

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for raw_token in trimmed.split(',') {
        let token = raw_token.trim();
        if token.is_empty() {
            return vec![false; total_chars];
        }
        let parsed = if let Some((lhs, rhs)) = token.split_once('-') {
            let lhs = lhs.trim();
            let rhs = rhs.trim();
            if lhs.is_empty()
                || rhs.is_empty()
                || !lhs.bytes().all(|b| b.is_ascii_digit())
                || !rhs.bytes().all(|b| b.is_ascii_digit())
            {
                return vec![false; total_chars];
            }
            let Ok(first) = lhs.parse::<usize>() else {
                return vec![false; total_chars];
            };
            let Ok(last) = rhs.parse::<usize>() else {
                return vec![false; total_chars];
            };
            if first < 1 || last < first {
                return vec![false; total_chars];
            }
            (first, last)
        } else {
            if !token.bytes().all(|b| b.is_ascii_digit()) {
                return vec![false; total_chars];
            }
            let Ok(first) = token.parse::<usize>() else {
                return vec![false; total_chars];
            };
            if first < 1 {
                return vec![false; total_chars];
            }
            (first, first)
        };
        ranges.push(parsed);
    }

    (0..total_chars)
        .map(|idx| {
            let number = idx + 1;
            let included = ranges
                .iter()
                .any(|&(first, last)| number >= first && number <= last);
            if invert { !included } else { included }
        })
        .collect()
}

/// Deterministic Effector `Voronoi Fracture` (backwards-compatible signature): clips `mesh` into
/// up to `cell_count` convex Voronoi fragments seeded by `seed` using Zoidium `effectorHash01`,
/// caps interior cuts (`material_slot = 1`), and offsets each fragment radially outward by `explode`.
#[must_use]
pub fn apply_voronoi_fracture(
    mesh: &MeshData,
    cell_count: u32,
    seed: u32,
    explode: f32,
) -> MeshData {
    let params = VoronoiFractureParams {
        cells: cell_count,
        seed: seed as i32,
        closed: true,
        distance: explode,
        ..VoronoiFractureParams::default()
    };
    apply_voronoi_fracture_with_params(mesh, &params, None, None)
}
