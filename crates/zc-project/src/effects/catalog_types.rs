use super::*;

/// Logical effect category matching Spec 04.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectCategory {
    GlowAndLight,
    BlurAndSharpen,
    ColorAndTone,
    KeyingAndMasking,
    OverlayAndComposite,
    DistortAndTransform,
    StylizeAndGlitch,
    Temporal,
    NodeAndGrading,
}

/// Static metadata describing a built-in or Zoidium plugin effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectDescriptor {
    pub id: &'static str,
    pub display_name: &'static str,
    pub category: EffectCategory,
    pub passes: u8,
    pub plugin_id: Option<&'static str>,
}

/// All 44 standard CM3 effect identifiers in canonical alphabetical order.
pub const STANDARD_EFFECT_IDS: [&str; 44] = [
    "anamorphicflare",
    "bloom",
    "boxblur",
    "brightnesscontrast",
    "chromakey",
    "colorcorrection",
    "colorgrading",
    "colorize",
    "coloroverlay",
    "crop",
    "cubelut",
    "directionalblur",
    "displacementmap",
    "duplicate",
    "edgedetection",
    "exposure",
    "fisheye",
    "flip",
    "fxaa",
    "gaussianblur",
    "glitch",
    "gradientoverlay",
    "grayscale",
    "hueshift",
    "lumakey",
    "mask",
    "mirror",
    "negative",
    "overlay",
    "pixelated",
    "pixelsort",
    "posterize",
    "pulse",
    "radialblur",
    "rgbshift",
    "scanlines",
    "shake",
    "sharpen",
    "shutter",
    "static",
    "swirl",
    "technicolor",
    "transform",
    "wavy",
];

/// Canonical OpenZoid Legacy ASCII font-family choices. The numeric saved value is the
/// zero-based index into this list.
pub const ASCII_FONT_ITEMS: [&str; 5] = [
    "consolas",
    "courier",
    "monospace",
    "source code pro",
    "serif",
];

/// Canonical OpenZoid Legacy ASCII character-set choices. The numeric saved value is the
/// zero-based index into this list.
pub const ASCII_CHARSET_ITEMS: [&str; 5] = ["standard", "blocks", "detailed", "minimal", "custom"];

/// Canonical OpenZoid Legacy Tracery connection choices. The numeric saved value is the
/// zero-based index into this list.
pub const TRACERY_LINE_TYPE_ITEMS: [&str; 4] = ["spline", "pcb traces", "smooth bend", "step bend"];

/// Canonical OpenZoid Legacy Tracery detection-quality choices.
pub const TRACERY_DETECTION_QUALITY_ITEMS: [&str; 4] = ["low", "medium", "high", "extreme"];
/// Canonical OpenZoid Legacy Tracery box-shape choices.
pub const TRACERY_BOX_SHAPE_ITEMS: [&str; 4] = ["rectangle", "square", "ellipse", "circle"];
/// Canonical OpenZoid Legacy Tracery box-fill choices.
pub const TRACERY_BOX_FILL_ITEMS: [&str; 4] = ["none", "solid", "diagonal hatch", "invert"];
/// Canonical OpenZoid Legacy Tracery marker-shape choices.
pub const TRACERY_MARKER_SHAPE_ITEMS: [&str; 4] = ["dot", "plus", "cross", "polygon"];
/// Canonical OpenZoid Legacy Tracery grid-mode choices.
pub const TRACERY_GRID_MODE_ITEMS: [&str; 2] = ["cartesian", "edge"];
/// Canonical OpenZoid Legacy Tracery label-mode choices.
pub const TRACERY_LABEL_MODE_ITEMS: [&str; 5] =
    ["coordinates", "dimensions", "area", "node id", "custom"];

/// Canonical Smart Motion Blur Lite analysis-quality choices. The numeric saved value is
/// the zero-based index into this list.
pub const ZSMB_QUALITY_ITEMS: [&str; 4] = ["full", "1/2", "1/4", "1/8"];

/// Returns the canonical zero-based choice list for an effect option parameter.
///
/// UI pickers, project defaults, import/export, and renderers must use this single source so
/// numeric saved values cannot drift apart. `None` means the parameter is not a shared choice
/// list owned by this catalog yet.
#[must_use]
pub fn effect_option_items(effect_id: &str, key: &str) -> Option<&'static [&'static str]> {
    let bare = effect_id
        .rsplit('/')
        .next()
        .unwrap_or(effect_id)
        .trim()
        .to_ascii_lowercase();
    match (bare.as_str(), key) {
        ("ascii", "fontFamily") => Some(&ASCII_FONT_ITEMS),
        ("ascii", "charset") => Some(&ASCII_CHARSET_ITEMS),
        ("tracery", "lineType") => Some(&TRACERY_LINE_TYPE_ITEMS),
        ("tracery", "detectionQuality") => Some(&TRACERY_DETECTION_QUALITY_ITEMS),
        ("tracery", "boxShape") => Some(&TRACERY_BOX_SHAPE_ITEMS),
        ("tracery", "boxFill") => Some(&TRACERY_BOX_FILL_ITEMS),
        ("tracery", "markerShape") => Some(&TRACERY_MARKER_SHAPE_ITEMS),
        ("tracery", "gridMode") => Some(&TRACERY_GRID_MODE_ITEMS),
        ("tracery", "labelMode") => Some(&TRACERY_LABEL_MODE_ITEMS),
        ("smart-motion-blur-lite", "quality") => Some(&ZSMB_QUALITY_ITEMS),
        _ => None,
    }
}

/// Resolves a serialized string choice against `items` case-insensitively.
#[must_use]
pub fn effect_option_index(items: &[&str], label: &str, default: usize) -> usize {
    let needle = label.trim();
    items
        .iter()
        .position(|item| item.eq_ignore_ascii_case(needle))
        .unwrap_or(default)
}

/// Zoidium toggleable native plugin effect identifiers (all 35 Zoidium manifest `nativeEffects` + `nodeeffect`).
pub const ZOIDIUM_PLUGIN_EFFECT_IDS: [&str; 36] = [
    "echo",
    "timeoffset",
    "posterizetime",
    "timeremap",
    "timedisplacement",
    "ccwidetime",
    "timedifference",
    "colorcurves",
    "radialblurspin",
    "dropshadow",
    "radialshadow",
    "colordiffkey",
    "advspill",
    "keycleaner",
    "linearcolorkey",
    "radiowaves",
    "beam",
    "numbers",
    "timecode",
    "ccpageturn",
    "cardwipe",
    "ccpixelpolly",
    "smartmotionblur",
    "layerinput",
    "layerinputdisplacement",
    "nodeeffect",
    "magiclooks",
    "vhs",
    "jpegdamage",
    "datamosh",
    "tracery",
    "ascii",
    "echo-legacy",
    "posterizetime-legacy",
    "sglow",
    "smart-motion-blur-lite",
];
