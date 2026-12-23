#![cfg(test)]

use super::*;

use crate::mesh::build_box;

#[test]
pub(crate) fn voronoi_stage_cache_matches_direct_and_caps_interior_cuts() {
    let cube = build_box(2.0, 2.0, 2.0);
    let params = VoronoiFractureParams {
        cells: 6,
        seed: 17,
        closed: true,
        distance: 0.45,
        spin_rad: 0.4,
        ..VoronoiFractureParams::default()
    };
    let stage = build_voronoi_fracture_stage(&cube, &params);
    assert!(
        stage.piece_centroids.len() >= 2,
        "expected multiple voronoi fragments, got {}",
        stage.piece_centroids.len()
    );
    let via_stage = apply_voronoi_fragment_motion(&stage, &params, None, None);
    let direct = apply_voronoi_fracture_with_params(&cube, &params, None, None);
    assert_eq!(via_stage.vertices.len(), direct.vertices.len());
    assert_eq!(via_stage.indices.len(), direct.indices.len());
    assert!(
        via_stage.vertices.iter().any(|v| v.material_slot == 1),
        "closed Voronoi fracture must emit capped interior triangles on material_slot=1"
    );
    for (a, b) in via_stage.vertices.iter().zip(direct.vertices.iter()) {
        for k in 0..3 {
            assert!(
                (a.position[k] - b.position[k]).abs() < 1e-4,
                "cached stage vertex mismatch: {:?} vs {:?}",
                a.position,
                b.position
            );
        }
    }
}
