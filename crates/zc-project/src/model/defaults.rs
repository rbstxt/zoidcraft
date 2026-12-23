use super::*;

pub(super) const fn default_true() -> bool {
    true
}

pub(super) const fn default_project_version() -> u32 {
    PROJECT_SCHEMA_VERSION
}

pub(super) const fn default_resolution() -> [u32; 2] {
    [1920, 1080]
}

pub(super) const fn default_fps() -> u32 {
    30
}

pub(super) const fn default_background_color() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

pub(super) const fn default_side_both() -> u32 {
    2
}

pub(super) fn default_blending() -> String {
    DEFAULT_BLENDING.to_owned()
}

pub(super) fn default_option_on() -> PropertyTrack {
    PropertyTrack::option(1)
}

pub(super) fn default_opacity_one() -> PropertyTrack {
    PropertyTrack::number(1.0)
}

pub(super) fn default_vec2_zero() -> PropertyTrack {
    PropertyTrack::vec2([0.0, 0.0])
}

pub(super) fn default_vec2_one() -> PropertyTrack {
    PropertyTrack::vec2([1.0, 1.0])
}

pub(super) fn default_vec3_zero() -> PropertyTrack {
    PropertyTrack::vec3([0.0, 0.0, 0.0])
}

pub(super) fn default_vec3_one() -> PropertyTrack {
    PropertyTrack::vec3([1.0, 1.0, 1.0])
}

pub(super) fn default_motion_blur_samples() -> PropertyTrack {
    PropertyTrack::number(16.0)
}

pub(super) fn default_motion_blur_shutter() -> PropertyTrack {
    PropertyTrack::number(0.5)
}

pub(super) fn default_motion_blur_track_frame() -> PropertyTrack {
    PropertyTrack::option(0)
}

pub(super) fn default_motion_blur_sensitivity() -> PropertyTrack {
    PropertyTrack::number(100.0)
}

pub(super) fn deserialize_track_or_number<'de, D>(
    deserializer: D,
    plain: impl FnOnce(&serde_json::Value) -> Option<PropertyTrack>,
) -> Result<PropertyTrack, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    if let Some(track) = plain(&value) {
        return Ok(track);
    }
    serde_json::from_value(value).map_err(serde::de::Error::custom)
}

pub(super) fn deserialize_number_track_or_number<'de, D>(
    deserializer: D,
) -> Result<PropertyTrack, D::Error>
where
    D: serde::Deserializer<'de>,
{
    deserialize_track_or_number(deserializer, |value| {
        value.as_f64().map(PropertyTrack::number)
    })
}

pub(super) fn deserialize_option_track_or_number<'de, D>(
    deserializer: D,
) -> Result<PropertyTrack, D::Error>
where
    D: serde::Deserializer<'de>,
{
    deserialize_track_or_number(deserializer, |value| {
        value
            .as_f64()
            .map(|n| PropertyTrack::option(n.round().max(0.0) as u32))
            .or_else(|| value.as_bool().map(|b| PropertyTrack::option(u32::from(b))))
    })
}

pub(super) const fn default_camera_mb_samples() -> u32 {
    4
}

pub(super) const fn default_one_f64() -> f64 {
    1.0
}

pub(super) const fn default_bevel_detail() -> u32 {
    3
}

pub(super) const fn default_bevel_profile() -> u32 {
    1
}

pub(super) const fn default_bevel_tension() -> f64 {
    0.5
}

pub(super) const fn default_tube_outer_radius() -> f64 {
    12.0
}

pub(super) const fn default_tube_inner_radius() -> f64 {
    8.0
}

pub(super) const fn default_tube_height() -> f64 {
    24.0
}

pub(super) const fn default_tube_radial_segments() -> u32 {
    24
}

pub(super) const fn default_gear_teeth() -> u32 {
    12
}

pub(super) const fn default_gear_inner_radius() -> f64 {
    10.0
}

pub(super) const fn default_gear_outer_radius() -> f64 {
    16.0
}

pub(super) const fn default_gear_thickness() -> f64 {
    6.0
}

pub(super) const fn default_gear_tooth_width() -> f64 {
    0.55
}

pub(super) const fn default_gear_bevel_size() -> f64 {
    0.3
}

pub(super) const fn default_gear_bevel_segments() -> u32 {
    2
}

pub(super) const fn default_helix_radius() -> f64 {
    14.0
}

pub(super) const fn default_helix_height() -> f64 {
    32.0
}

pub(super) const fn default_helix_turns() -> f64 {
    3.0
}

pub(super) const fn default_helix_tube_radius() -> f64 {
    2.0
}

pub(super) const fn default_helix_path_segments() -> u32 {
    64
}

pub(super) const fn default_helix_radial_segments() -> u32 {
    8
}

pub(super) fn default_spline_points() -> Vec<[f64; 3]> {
    vec![[-20.0, 0.0, 0.0], [0.0, 20.0, 0.0], [20.0, 0.0, 0.0]]
}

pub(super) fn default_spline_interpolation() -> String {
    "Cubic".to_owned()
}

pub(super) const fn default_spline_thickness() -> f64 {
    2.0
}

pub(super) fn default_gradient_white() -> Vec<GradientStop> {
    GradientStop::white_default()
}

pub(super) fn default_spline_gradient_space() -> String {
    "Curve".to_owned()
}

pub(super) const fn default_spline_path_segments() -> u32 {
    16
}

pub(super) const fn default_spline_radial_segments() -> u32 {
    8
}

pub(super) fn default_spline_caps() -> String {
    "Both".to_owned()
}

pub(super) fn default_spline_cap_style() -> String {
    "Flat".to_owned()
}

pub(super) fn default_vibrate_frequency() -> PropertyTrack {
    PropertyTrack::number(2.0)
}

pub(super) fn default_focal_length() -> PropertyTrack {
    PropertyTrack::number(35.0)
}

pub(super) const fn default_film_gate() -> f64 {
    36.0
}
