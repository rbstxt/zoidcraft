#![cfg(test)]

use super::*;

use crate::scene3d::IES_ATLAS_WIDTH;

pub(crate) fn asymmetric_test_ies() -> ParsedIes {
    parse_ies_lm63(
        "IESNA:LM-63-2002\n[TEST]\nTILT=NONE\n\
         1 1000 1 2 2 1 1 1 1 1 1 1 1\n\
         0 90\n0 90\n1 0\n0.2 0\n",
    )
    .expect("synthetic IES must parse")
}

#[test]
pub(crate) fn lm63_type_c_keeps_horizontal_c_planes_independent() {
    let profile = asymmetric_test_ies();
    assert!((sample_ies_lm63(&profile, 0.0, 0.0) - 1.0).abs() < 1e-5);
    assert!((sample_ies_lm63(&profile, 0.0, 90.0) - 0.2).abs() < 1e-5);
    assert!((sample_ies_lm63(&profile, 0.0, 270.0) - 0.2).abs() < 1e-5);
    assert!((sample_ies_lm63(&profile, 0.0, 45.0) - 0.6).abs() < 1e-5);
    // Type C profiles emit nothing beyond their declared vertical range.
    assert_eq!(sample_ies_lm63(&profile, 135.0, 0.0), 0.0);
}

#[test]
pub(crate) fn photometric_atlas_rows_encode_horizontal_variation() {
    let parsed = asymmetric_test_ies();
    let atlas = ies_profile_from_parsed(&parsed).atlas_rgba8;
    let row0 = atlas[0];
    let row16 = atlas[(16 * IES_ATLAS_WIDTH) * 4];
    assert_eq!(row0, 255);
    assert!(
        row16 < 80,
        "90-degree row must retain the dim C-plane, got {row16}"
    );
    assert_ne!(row0, row16);
}

#[test]
pub(crate) fn target_light_direction_uses_default_origin_like_zoidium() {
    let direction = target_light_direction(Vec3::new(0.0, 10.0, 0.0), Vec3::ZERO, Vec3::Z);
    assert!((direction - Vec3::NEG_Y).length() < 1e-5);
    assert_eq!(
        target_light_direction(Vec3::ZERO, Vec3::ZERO, Vec3::Z),
        Vec3::Z
    );
    assert_eq!(
        target_light_direction(Vec3::ZERO, Vec3::ZERO, Vec3::NEG_Z),
        Vec3::NEG_Z
    );
}

#[test]
pub(crate) fn rectangular_light_width_axis_matches_three_look_at_frame() {
    let horizontal = rectangular_light_width_axis(Vec3::NEG_Z);
    assert!((horizontal - Vec3::NEG_X).length() < 1e-5);
    let diagonal = rectangular_light_width_axis(Vec3::new(1.0, -1.0, -1.0).normalize());
    assert!(diagonal.dot(Vec3::new(1.0, -1.0, -1.0).normalize()).abs() < 1e-5);
    assert!((diagonal.length() - 1.0).abs() < 1e-5);
    let vertical = rectangular_light_width_axis(Vec3::NEG_Y);
    assert!((vertical - Vec3::X).length() < 1e-3);
}

#[test]
pub(crate) fn non_type_c_or_tilted_ies_is_rejected() {
    assert!(
        parse_ies_lm63("TILT=INCLUDE\n1 2 0 1\n1 1 1 2 1 1 1 1 1 1 1 1 1\n0 90\n0\n1 0\n")
            .is_none()
    );
    assert!(parse_ies_lm63("TILT=NONE\n1 1 1 2 1 2 1 1 1 1 1 1 1\n0 90\n0\n1 0\n").is_none());
}
