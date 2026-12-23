use super::*;

/// All 16 Zoidium `nativeEffects` GPU shaders `(effect_id, fragment_wgsl_body)`.
pub const NATIVE_FX_EFFECT_SHADERS: [(&str, &str); 16] = [
    ("timedisplacement", SHADER_TIME_DISPLACEMENT),
    ("ccwidetime", SHADER_CC_WIDE_TIME),
    ("timedifference", SHADER_TIME_DIFFERENCE),
    ("colordiffkey", SHADER_COLOR_DIFF_KEY),
    ("advspill", SHADER_ADV_SPILL),
    ("keycleaner", SHADER_KEY_CLEANER),
    ("linearcolorkey", SHADER_LINEAR_COLOR_KEY),
    ("radiowaves", SHADER_RADIO_WAVES),
    ("beam", SHADER_BEAM),
    ("numbers", SHADER_TEXT_FIELD),
    ("timecode", SHADER_TEXT_FIELD),
    ("ccpageturn", SHADER_CC_PAGE_TURN),
    ("cardwipe", SHADER_CARD_WIPE),
    ("ccpixelpolly", SHADER_CC_PIXEL_POLLY),
    ("radialshadow", SHADER_RADIAL_SHADOW),
    ("layerinputdisplacement", SHADER_LAYER_INPUT_DISPLACEMENT),
];

/// Internal & Wave 2D helper shaders `(effect_id, fragment_wgsl_body)`.
pub const HELPER_EFFECT_SHADERS: [(&str, &str); 3] = [
    ("framemix", SHADER_FRAME_MIX),
    ("shutteraccum", SHADER_SHUTTER_ACCUM),
    ("magiclooks_tool", SHADER_MAGIC_LOOKS_TOOL),
];
