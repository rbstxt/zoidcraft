//! Canonical Trapcode Suite option ordering shared by the renderer, session defaults,
//! project interchange, and the object inspectors.
//!
//! The numeric order is the Zoidium order. Keeping the labels and parsers here prevents
//! the editor and renderer from drifting when a new shape is inserted or renamed.

/// Particular emitter types (`emitterType`): point, box volume, sphere volume.
pub const TRAPCODE_PARTICULAR_EMITTER_TYPES: [&str; 3] = ["point", "box", "sphere"];

/// Form base lattice types (`baseFormType`).
pub const TRAPCODE_FORM_BASE_TYPES: [&str; 8] = [
    "box-grid",
    "sphere",
    "sphere-grid",
    "cylinder",
    "circle",
    "plane",
    "3D model",
    "text/mask",
];

/// Plexus primitive types (`primitiveShape`).
pub const TRAPCODE_PLEXUS_PRIMITIVE_SHAPES: [&str; 5] =
    ["box", "sphere", "cylinder", "plane", "ring"];

/// Plexus geometry source types (`geometryType`).
pub const TRAPCODE_PLEXUS_GEOMETRY_TYPES: [&str; 6] = [
    "layers",
    "paths",
    "obj",
    "primitives",
    "instances",
    "slicer",
];

pub const TRAPCODE_PLEXUS_MAX_POINTS: u32 = 60_000;
pub const TRAPCODE_PLEXUS_MAX_LINK_POINTS: usize = 12_000;
pub const TRAPCODE_PLEXUS_MAX_CONNECTIONS: u32 = 10;

fn parse_numeric_option(text: &str) -> Option<u32> {
    text.trim().parse::<u32>().ok()
}

/// Parses a Particular emitter type string using the canonical Zoidium order.
#[must_use]
pub fn parse_particular_emitter_type(text: &str, fallback: u32) -> u32 {
    if let Some(index) = parse_numeric_option(text) {
        return index.min(2);
    }
    match text.trim().to_ascii_lowercase().as_str() {
        "point" => 0,
        "box" | "cube" => 1,
        "sphere" | "ball" => 2,
        _ => fallback.min(2),
    }
}

/// Parses a Form base type string using the canonical Zoidium order.
#[must_use]
pub fn parse_form_base_type(text: &str, fallback: u32) -> u32 {
    if let Some(index) = parse_numeric_option(text) {
        return index.min(7);
    }
    match text.trim().to_ascii_lowercase().as_str() {
        "box-grid" | "box" | "grid" => 0,
        "sphere" | "fibonacci" => 1,
        "sphere-grid" | "sphere_grid" | "spheregrid" => 2,
        "cylinder" => 3,
        "circle" | "rings" => 4,
        "plane" | "grid2d" => 5,
        "3d model" | "3d-model" | "model" => 6,
        "text/mask" | "text-mask" | "text" | "mask" => 7,
        _ => fallback.min(7),
    }
}

/// Parses a Plexus geometry source string using the canonical Zoidium order.
#[must_use]
pub fn parse_plexus_geometry_type(text: &str, fallback: u32) -> u32 {
    if let Some(index) = parse_numeric_option(text) {
        return index.min(5);
    }
    match text.trim().to_ascii_lowercase().as_str() {
        "layers" | "layer" | "image" | "images" => 0,
        "paths" | "path" => 1,
        "obj" | "object" | "mesh" => 2,
        "primitives" | "primitive" => 3,
        "instances" | "instance" => 4,
        "slicer" | "slices" => 5,
        _ => fallback.min(5),
    }
}

/// Parses a Plexus primitive shape string using the canonical Zoidium order.
#[must_use]
pub fn parse_plexus_primitive_shape(text: &str, fallback: u32) -> u32 {
    if let Some(index) = parse_numeric_option(text) {
        return index.min(4);
    }
    match text.trim().to_ascii_lowercase().as_str() {
        "box" | "cube" => 0,
        "sphere" | "fibonacci" => 1,
        "cylinder" => 2,
        "plane" | "grid" => 3,
        "ring" | "torus" | "circle" => 4,
        _ => fallback.min(4),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_labels_parse_to_their_own_renderer_indexes() {
        for (index, label) in TRAPCODE_PARTICULAR_EMITTER_TYPES.iter().enumerate() {
            assert_eq!(parse_particular_emitter_type(label, 0), index as u32);
        }
        for (index, label) in TRAPCODE_FORM_BASE_TYPES.iter().enumerate() {
            assert_eq!(parse_form_base_type(label, 0), index as u32);
        }
        for (index, label) in TRAPCODE_PLEXUS_PRIMITIVE_SHAPES.iter().enumerate() {
            assert_eq!(parse_plexus_primitive_shape(label, 0), index as u32);
        }
        for (index, label) in TRAPCODE_PLEXUS_GEOMETRY_TYPES.iter().enumerate() {
            assert_eq!(parse_plexus_geometry_type(label, 0), index as u32);
        }
    }

    #[test]
    fn numeric_strings_use_the_same_order() {
        assert_eq!(parse_particular_emitter_type("0", 2), 0);
        assert_eq!(parse_particular_emitter_type("1", 0), 1);
        assert_eq!(parse_particular_emitter_type("2", 0), 2);
        assert_eq!(parse_plexus_primitive_shape("0", 4), 0);
        assert_eq!(parse_plexus_primitive_shape("1", 0), 1);
        assert_eq!(parse_plexus_primitive_shape("4", 0), 4);
    }
}
