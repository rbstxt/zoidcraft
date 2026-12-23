use super::*;

pub(super) enum SpriteField {
    Circle,
    Square,
    Polygon(Vec<[f32; 2]>),
    OutlinePolygon(Vec<[f32; 2]>),
    RingOutline,
    RingDouble,
    SquareOutline,
    RoundedSquare,
    RoundedSquareOutline,
    Plus,
    PlusCutSquare,
    Cross,
    CrossOutline,
    LineHorizontal,
    LineVertical,
    Grid,
    DotGrid,
    RadialLines,
    Spiral,
    Snowflake(Vec<[f32; 4]>),
    Lattice,
    ConcentricRings,
    BrokenRing,
    FlareGlowRing,
    FlareHalo,
    FlareDoubleHalo,
    FlareBlob,
    FlareOrbSoft,
    FlareBurst {
        rays: Vec<PpRay>,
        long_rays: Vec<PpRay>,
        soft_rays: Vec<PpRay>,
        detail_rays: Vec<PpRay>,
    },
    FlareBurstSoft(Vec<PpRay>),
    FlareNeedles {
        rays: Vec<PpRay>,
        long_rays: Vec<PpRay>,
    },
    FlareStarburstFine {
        rays: Vec<PpRay>,
        near_rays: Vec<PpRay>,
        long_rays: Vec<PpRay>,
        soft_rays: Vec<PpRay>,
    },
    FlareStarburstDust {
        rays: Vec<PpRay>,
        long_rays: Vec<PpRay>,
    },
    FlareEightRay {
        base_rays: Vec<PpRay>,
        near_rays: Vec<PpRay>,
        mid_rays: Vec<PpRay>,
        long_rays: Vec<PpRay>,
    },
    FlareStreakThin,
    FlareStreakWide,
    FlareStreakGlow,
    FlareVerticalStreak,
    FlareCrossbeam,
    FlareFourdot,
    FlareFourdotSoft,
    FlareSixdot,
    FlareRingStreak,
    FlareRipple,
    FlareSpectral,
    FlareGlint,
    Spark,
}

impl SpriteField {
    pub(super) fn from_canonical(id: &str) -> Option<(Self, bool)> {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_8};
        let optical = id.starts_with("flare_")
            || matches!(
                id,
                "circle_soft"
                    | "soft_circle"
                    | "soft_glow"
                    | "glow"
                    | "dot_soft"
                    | "orb_soft"
                    | "spark"
                    | "sparks"
                    | "star_glow"
                    | "bokeh"
                    | "bokeh_ring"
                    | "streak"
                    | "smoke"
                    | "cloud"
            );
        let field = match id {
            "circle" | "dot" => Self::Circle,
            "circle_soft" | "soft_circle" | "soft_glow" | "glow" | "dot_soft" | "orb_soft" => {
                Self::FlareOrbSoft
            }
            "spark" | "sparks" => Self::Spark,
            "bokeh" | "bokeh_ring" | "ring" => Self::FlareGlowRing,
            "streak" | "flare_streak" => Self::FlareStreakThin,
            "smoke" | "cloud" => Self::FlareBlob,
            "square" => Self::Square,
            "triangle" => Self::Polygon(pp_regular_polygon_verts(3, 0.79, -FRAC_PI_2)),
            "pentagon" => Self::Polygon(pp_regular_polygon_verts(5, 0.75, -FRAC_PI_2)),
            "hexagon" => Self::Polygon(pp_regular_polygon_verts(6, 0.75, -FRAC_PI_2)),
            "octagon" => Self::Polygon(pp_regular_polygon_verts(8, 0.75, -FRAC_PI_2)),
            "diamond" => Self::Polygon(pp_regular_polygon_verts(4, 0.79, 0.0)),
            "ring_outline" => Self::RingOutline,
            "ring_double" => Self::RingDouble,
            "triangle_outline" => {
                Self::OutlinePolygon(pp_regular_polygon_verts(3, 0.79, -FRAC_PI_2))
            }
            "square_outline" => Self::SquareOutline,
            "rounded_square" => Self::RoundedSquare,
            "rounded_square_outline" => Self::RoundedSquareOutline,
            "hexagon_outline" => {
                Self::OutlinePolygon(pp_regular_polygon_verts(6, 0.77, -FRAC_PI_2))
            }
            "plus" => Self::Plus,
            "plus_cut_square" => Self::PlusCutSquare,
            "cross" => Self::Cross,
            "cross_outline" => Self::CrossOutline,
            "line_horizontal" => Self::LineHorizontal,
            "line_vertical" => Self::LineVertical,
            "grid" => Self::Grid,
            "dot_grid" => Self::DotGrid,
            "radial_lines" => Self::RadialLines,
            "spiral" => Self::Spiral,
            "snowflake" => {
                let mut segs = Vec::with_capacity(30);
                for i in 0..6 {
                    let angle = (TAU * i as f32) / 6.0;
                    let ux = angle.cos();
                    let uy = angle.sin();
                    segs.push([0.0, 0.0, ux * 0.80, uy * 0.80]);
                    for dist in [0.30_f32, 0.50_f32] {
                        for side in [-1.0_f32, 1.0_f32] {
                            let ba = angle + side * PI / 5.0;
                            let bx = ux * dist;
                            let by = uy * dist;
                            segs.push([bx, by, bx + ba.cos() * 0.18, by + ba.sin() * 0.18]);
                        }
                    }
                }
                Self::Snowflake(segs)
            }
            "lattice" => Self::Lattice,
            "concentric_rings" => Self::ConcentricRings,
            "broken_ring" => Self::BrokenRing,
            "star_4" | "star4" | "star_4pt" | "star_four" => {
                Self::Polygon(pp_star_verts(4, 0.86, 0.22, -FRAC_PI_2))
            }
            "star_glow" | "star" => Self::FlareGlint,
            "star_5" => Self::Polygon(pp_star_verts(5, 0.80, 0.35, -FRAC_PI_2)),
            "star_6" => Self::Polygon(pp_star_verts(6, 0.79, 0.39, 0.0)),
            "star_8" => Self::Polygon(pp_star_verts(8, 0.79, 0.47, FRAC_PI_8)),
            "flare_glow_ring" => Self::FlareGlowRing,
            "flare_halo" => Self::FlareHalo,
            "flare_double_halo" => Self::FlareDoubleHalo,
            "flare_blob" => Self::FlareBlob,
            "flare_orb_soft" => Self::FlareOrbSoft,
            "flare_burst" => {
                const MAIN: &[(f32, f32, f32, f32)] = &[
                    (9.0, 0.82, 0.0060, 0.23),
                    (21.0, 0.78, 0.0065, 0.24),
                    (28.0, 0.86, 0.0048, 0.22),
                    (36.0, 0.75, 0.0070, 0.21),
                    (44.0, 0.90, 0.0062, 0.29),
                    (54.0, 0.77, 0.0055, 0.23),
                    (62.0, 0.84, 0.0048, 0.22),
                    (76.0, 0.70, 0.0060, 0.18),
                    (85.0, 0.89, 0.0050, 0.23),
                    (98.0, 0.83, 0.0058, 0.24),
                    (105.0, 0.76, 0.0064, 0.26),
                    (112.0, 0.92, 0.0046, 0.22),
                    (122.0, 0.78, 0.0060, 0.20),
                    (127.0, 0.86, 0.0052, 0.23),
                    (136.0, 0.74, 0.0068, 0.19),
                    (146.0, 0.82, 0.0052, 0.20),
                    (155.0, 0.91, 0.0058, 0.25),
                    (169.0, 0.78, 0.0060, 0.24),
                    (182.0, 0.86, 0.0058, 0.28),
                    (198.0, 0.80, 0.0066, 0.21),
                    (207.0, 0.93, 0.0050, 0.25),
                    (215.0, 0.78, 0.0058, 0.21),
                    (225.0, 0.84, 0.0048, 0.18),
                    (235.0, 0.76, 0.0068, 0.22),
                    (249.0, 0.82, 0.0056, 0.20),
                    (259.0, 0.74, 0.0060, 0.19),
                    (266.0, 0.90, 0.0050, 0.21),
                    (282.0, 0.80, 0.0058, 0.21),
                    (291.0, 0.88, 0.0050, 0.23),
                    (309.0, 0.76, 0.0062, 0.20),
                    (328.0, 0.84, 0.0056, 0.22),
                    (351.0, 0.80, 0.0060, 0.21),
                ];
                const LONG: &[(f32, f32, f32, f32)] = &[
                    (9.0, 0.94, 0.0020, 0.11),
                    (28.0, 0.95, 0.0018, 0.10),
                    (44.0, 0.98, 0.0020, 0.12),
                    (62.0, 0.96, 0.0017, 0.10),
                    (85.0, 0.97, 0.0018, 0.11),
                    (105.0, 0.95, 0.0018, 0.12),
                    (127.0, 0.98, 0.0017, 0.10),
                    (155.0, 0.96, 0.0019, 0.11),
                    (182.0, 0.98, 0.0018, 0.13),
                    (207.0, 0.95, 0.0018, 0.11),
                    (235.0, 0.97, 0.0018, 0.10),
                    (266.0, 0.98, 0.0017, 0.10),
                    (291.0, 0.96, 0.0018, 0.12),
                    (328.0, 0.95, 0.0018, 0.10),
                ];
                const SOFT: &[(f32, f32, f32, f32)] = &[
                    (21.0, 0.70, 0.022, 0.11),
                    (44.0, 0.76, 0.026, 0.13),
                    (76.0, 0.64, 0.030, 0.09),
                    (105.0, 0.72, 0.024, 0.12),
                    (136.0, 0.68, 0.028, 0.10),
                    (169.0, 0.76, 0.024, 0.12),
                    (207.0, 0.80, 0.026, 0.13),
                    (249.0, 0.70, 0.028, 0.10),
                    (291.0, 0.74, 0.024, 0.12),
                    (328.0, 0.72, 0.026, 0.11),
                ];
                const DETAIL: &[(f32, f32, f32, f32)] = &[
                    (4.0, 0.92, 0.0022, 0.15),
                    (17.0, 0.88, 0.0025, 0.14),
                    (30.0, 0.86, 0.0020, 0.13),
                    (38.0, 0.90, 0.0024, 0.12),
                    (54.0, 0.92, 0.0022, 0.14),
                    (68.0, 0.86, 0.0020, 0.12),
                    (75.0, 0.90, 0.0024, 0.11),
                    (87.0, 0.92, 0.0020, 0.12),
                    (97.0, 0.88, 0.0022, 0.13),
                    (113.0, 0.90, 0.0020, 0.12),
                    (123.0, 0.94, 0.0024, 0.14),
                    (128.0, 0.86, 0.0020, 0.11),
                    (136.0, 0.90, 0.0022, 0.12),
                    (155.0, 0.88, 0.0020, 0.13),
                    (169.0, 0.94, 0.0022, 0.12),
                    (189.0, 0.90, 0.0024, 0.14),
                    (200.0, 0.92, 0.0020, 0.12),
                    (214.0, 0.88, 0.0022, 0.13),
                    (230.0, 0.92, 0.0020, 0.12),
                    (236.0, 0.86, 0.0024, 0.11),
                    (258.0, 0.90, 0.0022, 0.13),
                    (274.0, 0.88, 0.0020, 0.12),
                    (279.0, 0.92, 0.0022, 0.13),
                    (285.0, 0.86, 0.0020, 0.11),
                    (302.0, 0.90, 0.0024, 0.12),
                    (315.0, 0.92, 0.0020, 0.13),
                    (327.0, 0.88, 0.0022, 0.12),
                    (335.0, 0.92, 0.0020, 0.11),
                    (340.0, 0.86, 0.0024, 0.12),
                    (346.0, 0.90, 0.0020, 0.11),
                ];
                Self::FlareBurst {
                    rays: MAIN
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k, 1.5, 0.16, 0.88))
                        .collect(),
                    long_rays: LONG
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k * 1.45, 1.5, 0.20, 0.98))
                        .collect(),
                    soft_rays: SOFT
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k, 1.5, 0.16, 0.88))
                        .collect(),
                    detail_rays: DETAIL
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k, 1.5, 0.16, 0.99))
                        .collect(),
                }
            }
            "flare_burst_soft" => Self::FlareBurstSoft(pp_deterministic_rays(
                22,
                19,
                (0.32, 0.89),
                (0.019, 0.050),
                0.68,
                Some(2.5),
            )),
            "flare_needles" => {
                const MAIN: &[(f32, f32, f32, f32)] = &[
                    (5.0, 0.86, 0.0050, 0.15),
                    (17.0, 0.82, 0.0044, 0.14),
                    (33.0, 0.90, 0.0052, 0.19),
                    (44.0, 0.78, 0.0046, 0.16),
                    (58.0, 0.86, 0.0050, 0.15),
                    (72.0, 0.92, 0.0042, 0.19),
                    (89.0, 0.84, 0.0048, 0.16),
                    (98.0, 0.76, 0.0042, 0.14),
                    (105.0, 0.90, 0.0048, 0.16),
                    (119.0, 0.82, 0.0044, 0.18),
                    (136.0, 0.94, 0.0048, 0.22),
                    (151.0, 0.80, 0.0046, 0.15),
                    (159.0, 0.92, 0.0042, 0.20),
                    (172.0, 0.76, 0.0048, 0.14),
                    (185.0, 0.90, 0.0046, 0.18),
                    (198.0, 0.82, 0.0048, 0.16),
                    (204.0, 0.75, 0.0040, 0.14),
                    (219.0, 0.88, 0.0050, 0.17),
                    (230.0, 0.80, 0.0046, 0.15),
                    (242.0, 0.91, 0.0044, 0.19),
                    (252.0, 0.84, 0.0048, 0.16),
                    (262.0, 0.76, 0.0040, 0.14),
                    (275.0, 0.90, 0.0048, 0.18),
                    (288.0, 0.82, 0.0046, 0.16),
                    (306.0, 0.88, 0.0044, 0.16),
                    (314.0, 0.94, 0.0048, 0.18),
                    (324.0, 0.78, 0.0042, 0.14),
                    (333.0, 0.86, 0.0048, 0.15),
                    (356.0, 0.90, 0.0046, 0.17),
                ];
                const LONG: &[(f32, f32, f32, f32)] = &[
                    (5.0, 0.97, 0.0016, 0.07),
                    (33.0, 0.99, 0.0015, 0.08),
                    (58.0, 0.98, 0.0015, 0.07),
                    (72.0, 0.97, 0.0016, 0.08),
                    (105.0, 0.99, 0.0015, 0.07),
                    (136.0, 0.98, 0.0015, 0.10),
                    (159.0, 0.99, 0.0014, 0.09),
                    (185.0, 0.98, 0.0015, 0.09),
                    (219.0, 0.99, 0.0015, 0.08),
                    (242.0, 0.98, 0.0016, 0.09),
                    (275.0, 0.99, 0.0014, 0.08),
                    (306.0, 0.98, 0.0015, 0.07),
                    (314.0, 0.99, 0.0015, 0.09),
                    (356.0, 0.98, 0.0016, 0.08),
                ];
                Self::FlareNeedles {
                    rays: MAIN
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k, 1.5, 0.16, 0.88))
                        .collect(),
                    long_rays: LONG
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k * 2.30, 1.5, 0.38, 0.99))
                        .collect(),
                }
            }
            "flare_starburst_fine" => {
                const FINE: &[(f32, f32, f32, f32)] = &[
                    (1.0, 0.76, 0.014, 0.24),
                    (11.0, 0.78, 0.016, 0.27),
                    (25.0, 0.72, 0.014, 0.23),
                    (36.0, 0.82, 0.018, 0.22),
                    (47.0, 0.76, 0.014, 0.27),
                    (66.0, 0.86, 0.016, 0.30),
                    (95.0, 0.72, 0.014, 0.22),
                    (104.0, 0.80, 0.017, 0.27),
                    (119.0, 0.88, 0.015, 0.32),
                    (135.0, 0.82, 0.016, 0.31),
                    (152.0, 0.78, 0.014, 0.28),
                    (166.0, 0.74, 0.015, 0.25),
                    (179.0, 0.84, 0.016, 0.22),
                    (188.0, 0.76, 0.014, 0.28),
                    (202.0, 0.88, 0.016, 0.30),
                    (219.0, 0.80, 0.015, 0.26),
                    (237.0, 0.70, 0.014, 0.21),
                    (249.0, 0.84, 0.016, 0.28),
                    (256.0, 0.75, 0.014, 0.23),
                    (284.0, 0.80, 0.015, 0.26),
                    (294.0, 0.88, 0.016, 0.30),
                    (310.0, 0.76, 0.014, 0.27),
                    (319.0, 0.73, 0.013, 0.21),
                    (333.0, 0.90, 0.017, 0.32),
                    (346.0, 0.74, 0.014, 0.22),
                    (358.0, 0.82, 0.015, 0.23),
                ];
                const LONG: &[(f32, f32, f32, f32)] = &[
                    (11.0, 0.97, 0.0022, 0.11),
                    (47.0, 0.95, 0.0020, 0.10),
                    (66.0, 0.98, 0.0022, 0.11),
                    (104.0, 0.96, 0.0020, 0.10),
                    (119.0, 0.99, 0.0022, 0.12),
                    (135.0, 0.97, 0.0020, 0.11),
                    (152.0, 0.96, 0.0021, 0.10),
                    (188.0, 0.98, 0.0020, 0.11),
                    (202.0, 0.99, 0.0021, 0.12),
                    (219.0, 0.97, 0.0020, 0.10),
                    (249.0, 0.96, 0.0021, 0.10),
                    (284.0, 0.98, 0.0020, 0.11),
                    (294.0, 0.99, 0.0022, 0.12),
                    (333.0, 0.98, 0.0021, 0.13),
                ];
                const SOFT: &[(f32, f32, f32, f32)] = &[
                    (25.0, 0.70, 0.030, 0.16),
                    (66.0, 0.76, 0.034, 0.18),
                    (104.0, 0.72, 0.030, 0.16),
                    (135.0, 0.74, 0.032, 0.18),
                    (166.0, 0.70, 0.028, 0.14),
                    (202.0, 0.78, 0.032, 0.18),
                    (237.0, 0.68, 0.030, 0.15),
                    (294.0, 0.76, 0.034, 0.18),
                    (333.0, 0.80, 0.032, 0.19),
                ];
                Self::FlareStarburstFine {
                    rays: FINE
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k * 0.78, 1.5, 0.16, 0.88))
                        .collect(),
                    near_rays: FINE
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k * 0.80, 1.5, 0.02, 0.38))
                        .collect(),
                    long_rays: LONG
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k * 1.35, 1.5, 0.16, 0.88))
                        .collect(),
                    soft_rays: SOFT
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k, 1.5, 0.16, 0.88))
                        .collect(),
                }
            }
            "flare_starburst_dust" => Self::FlareStarburstDust {
                rays: pp_deterministic_rays(
                    42,
                    71,
                    (0.31, 0.95),
                    (0.0028, 0.0078),
                    0.35,
                    Some(1.25),
                ),
                long_rays: pp_deterministic_rays(
                    96,
                    181,
                    (0.37, 0.97),
                    (0.0014, 0.0040),
                    0.13,
                    Some(1.05),
                ),
            },
            "flare_eight_ray" => {
                const EIGHT: &[(f32, f32, f32, f32)] = &[
                    (14.0, 0.72, 0.030, 0.27),
                    (48.0, 0.78, 0.036, 0.31),
                    (79.0, 0.84, 0.042, 0.37),
                    (105.0, 0.86, 0.045, 0.40),
                    (151.0, 0.86, 0.044, 0.39),
                    (216.0, 0.82, 0.038, 0.33),
                    (253.0, 0.88, 0.046, 0.39),
                    (311.0, 0.80, 0.038, 0.31),
                    (352.0, 0.74, 0.028, 0.25),
                    (191.0, 0.70, 0.028, 0.24),
                ];
                Self::FlareEightRay {
                    base_rays: EIGHT
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k * 0.38, 0.85, 0.16, 0.88))
                        .collect(),
                    near_rays: EIGHT
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k * 1.50, 0.85, 0.03, 0.42))
                        .collect(),
                    mid_rays: EIGHT
                        .iter()
                        .map(|&(d, l, w, k)| PpRay::from_deg(d, l, w, k * 1.00, 0.85, 0.04, 0.72))
                        .collect(),
                    long_rays: EIGHT
                        .iter()
                        .map(|&(d, _, _, _)| PpRay::from_deg(d, 0.99, 0.004, 0.13, 1.5, 0.38, 0.99))
                        .collect(),
                }
            }
            "flare_streak_thin" => Self::FlareStreakThin,
            "flare_streak_wide" => Self::FlareStreakWide,
            "flare_streak_glow" => Self::FlareStreakGlow,
            "flare_vertical_streak" => Self::FlareVerticalStreak,
            "flare_crossbeam" => Self::FlareCrossbeam,
            "flare_fourdot" => Self::FlareFourdot,
            "flare_fourdot_soft" => Self::FlareFourdotSoft,
            "flare_sixdot" => Self::FlareSixdot,
            "flare_ring_streak" => Self::FlareRingStreak,
            "flare_ripple" => Self::FlareRipple,
            "flare_spectral" => Self::FlareSpectral,
            "flare_glint" => Self::FlareGlint,
            _ => return None,
        };
        Some((field, optical))
    }

    pub(super) fn eval(&self, x: f32, y: f32) -> f32 {
        use std::f32::consts::FRAC_1_SQRT_2;
        let r = x.hypot(y);
        match self {
            Self::Circle => pp_coverage(r - 0.74, 0.014),
            Self::Square => pp_coverage(pp_dist_box(x, y, 0.70, 0.70), 0.014),
            Self::Polygon(verts) => pp_coverage(pp_polygon_signed_dist(x, y, verts), 0.012),
            Self::OutlinePolygon(verts) => {
                pp_gaussian(pp_polygon_signed_dist(x, y, verts).abs(), 0.024)
            }
            Self::RingOutline => pp_ring(r, 0.64, 0.035, 1.0),
            Self::RingDouble => pp_ring(r, 0.49, 0.028, 0.95).max(pp_ring(r, 0.72, 0.025, 0.84)),
            Self::SquareOutline => pp_gaussian(pp_dist_box(x, y, 0.69, 0.69).abs(), 0.030),
            Self::RoundedSquare => pp_coverage(pp_sd_rounded_box(x, y, 0.72, 0.72, 0.13), 0.014),
            Self::RoundedSquareOutline => {
                pp_gaussian(pp_sd_rounded_box(x, y, 0.70, 0.70, 0.13).abs(), 0.030)
            }
            Self::Plus => pp_coverage(pp_dist_box(x, y, 0.18, 0.73), 0.013)
                .max(pp_coverage(pp_dist_box(x, y, 0.73, 0.18), 0.013)),
            Self::PlusCutSquare => {
                let plus = pp_coverage(pp_dist_box(x, y, 0.18, 0.73), 0.013)
                    .max(pp_coverage(pp_dist_box(x, y, 0.73, 0.18), 0.013));
                let cutout = 1.0 - pp_coverage(pp_dist_box(x, y, 0.34, 0.34), 0.018);
                plus * cutout
            }
            Self::Cross => {
                let da = (x + y) * FRAC_1_SQRT_2;
                let db = (x - y) * FRAC_1_SQRT_2;
                pp_coverage(pp_dist_box(da, db, 0.18, 0.73), 0.013)
                    .max(pp_coverage(pp_dist_box(da, db, 0.73, 0.18), 0.013))
            }
            Self::CrossOutline => {
                let da = ((x + y) * FRAC_1_SQRT_2).abs();
                let db = ((x - y) * FRAC_1_SQRT_2).abs();
                let a = pp_gaussian(da - 0.18, 0.028) * (1.0 - pp_smoothstep(0.68, 0.76, db));
                let b = pp_gaussian(db - 0.18, 0.028) * (1.0 - pp_smoothstep(0.68, 0.76, da));
                a.max(b)
            }
            Self::LineHorizontal => {
                pp_gaussian(y, 0.020) * (1.0 - pp_smoothstep(0.77, 0.86, x.abs()))
            }
            Self::LineVertical => {
                pp_gaussian(x, 0.020) * (1.0 - pp_smoothstep(0.77, 0.86, y.abs()))
            }
            Self::Grid => {
                let gx = pp_periodic_dist(x, 0.27);
                let gy = pp_periodic_dist(y, 0.27);
                let edge = x.abs().max(y.abs());
                pp_gaussian(gx, 0.012).max(pp_gaussian(gy, 0.012))
                    * (1.0 - pp_smoothstep(0.78, 0.86, edge))
            }
            Self::DotGrid => {
                let ix = (x / 0.23).round().clamp(-3.0, 3.0);
                let iy = (y / 0.23).round().clamp(-3.0, 3.0);
                let dx = x - ix * 0.23;
                let dy = y - iy * 0.23;
                let best = pp_gaussian_sq(dx * dx + dy * dy, 0.040);
                best * (1.0 - pp_smoothstep(0.78, 0.88, x.abs().max(y.abs())))
            }
            Self::RadialLines => {
                const RADIAL_SC: [(f32, f32); 12] = [
                    (0.0, 1.0),
                    (0.5, 0.866_025_4),
                    (0.866_025_4, 0.5),
                    (1.0, 0.0),
                    (0.866_025_4, -0.5),
                    (0.5, -0.866_025_4),
                    (0.0, -1.0),
                    (-0.5, -0.866_025_4),
                    (-0.866_025_4, -0.5),
                    (-1.0, 0.0),
                    (-0.866_025_4, 0.5),
                    (-0.5, 0.866_025_4),
                ];
                let radial_mask =
                    pp_smoothstep(0.04, 0.15, r) * (1.0 - pp_smoothstep(0.78, 0.86, r));
                let mut min_d = f32::INFINITY;
                for &(s, c) in &RADIAL_SC {
                    min_d = min_d.min((x * s - y * c).abs());
                }
                pp_gaussian(min_d, 0.012) * radial_mask
            }
            Self::Spiral => {
                let angle = y.atan2(x);
                let turns = angle - r * 9.4;
                let d = (turns * 0.5).sin().abs();
                pp_gaussian(d, 0.065)
                    * pp_smoothstep(0.08, 0.18, r)
                    * (1.0 - pp_smoothstep(0.76, 0.86, r))
            }
            Self::Snowflake(segs) => {
                let mut min_d2 = f32::INFINITY;
                for &[ax, ay, bx, by] in segs {
                    min_d2 = min_d2.min(pp_segment_dist_sq(x, y, ax, ay, bx, by));
                }
                pp_gaussian_sq(min_d2, 0.015)
            }
            Self::Lattice => {
                let d1 = pp_periodic_dist(x + y, 0.34);
                let d2 = pp_periodic_dist(x - y, 0.34);
                pp_gaussian(d1.min(d2), 0.012)
                    * (1.0 - pp_smoothstep(0.80, 0.88, x.abs().max(y.abs())))
            }
            Self::ConcentricRings => {
                let min_d = [0.20_f32, 0.39, 0.58, 0.77]
                    .into_iter()
                    .fold(f32::INFINITY, |acc, rr| acc.min((r - rr).abs()));
                0.92 * pp_gaussian(min_d, 0.014)
            }
            Self::BrokenRing => {
                let angle = y.atan2(x);
                let base = pp_ring(r, 0.65, 0.026, 0.98);
                let gap = [0.0_f32, TAU / 3.0, 2.0 * TAU / 3.0]
                    .into_iter()
                    .fold(PI, |min_g, g| min_g.min(pp_angle_dist(angle, g)));
                base * pp_smoothstep(0.04, 0.10, gap)
            }
            Self::FlareGlowRing => pp_flare_core(r, 0.030, 1.04, Some((0.074, 0.50)), 0.24, 0.08)
                .max(pp_gaussian(r, 0.13) * 0.24)
                .max(pp_power_glow(r, 0.95, 0.12, 1.30))
                .max(pp_ring(r, 0.176, 0.018, 0.25)),
            Self::FlareHalo => (pp_gaussian(r, 0.030) * 1.28)
                .clamp(0.0, 1.0)
                .max(pp_gaussian(r, 0.30) * 0.22)
                .max(pp_ring(r, 0.43, 0.023, 0.74)),
            Self::FlareDoubleHalo => (pp_gaussian(r, 0.030) * 1.28)
                .clamp(0.0, 1.0)
                .max(pp_gaussian(r, 0.20) * 0.18)
                .max(pp_ring(r, 0.29, 0.019, 0.76))
                .max(pp_ring(r, 0.57, 0.023, 0.54)),
            Self::FlareBlob => pp_flare_core(r, 0.038, 1.04, Some((0.120, 0.45)), 0.24, 0.10)
                .max(pp_power_glow(r, 0.95, 0.17, 1.30)),
            Self::FlareOrbSoft => (1.0 - pp_smoothstep(0.25, 0.47, r))
                .max(pp_gaussian(r, 0.11) * 0.94)
                .max(pp_ring(r, 0.40, 0.030, 0.30)),
            Self::FlareBurst {
                rays,
                long_rays,
                soft_rays,
                detail_rays,
            } => pp_flare_core(r, 0.050, 1.05, Some((0.100, 0.48)), 0.25, 0.17)
                .max(pp_power_glow(r, 0.95, 0.080, 1.10))
                .max(pp_eval_rays_max(rays, x, y))
                .max(pp_eval_rays_screen(long_rays, x, y))
                .max(pp_eval_rays_max(soft_rays, x, y))
                .max(pp_eval_rays_screen(detail_rays, x, y)),
            Self::FlareBurstSoft(rays) => {
                pp_flare_core(r, 0.050, 1.28, None, 0.32, 0.28).max(pp_eval_rays_max(rays, x, y))
            }
            Self::FlareNeedles { rays, long_rays } => {
                pp_flare_core(r, 0.032, 1.28, Some((0.060, 0.72)), 0.26, 0.10)
                    .max(pp_gaussian(r, 0.130) * 0.25)
                    .max(pp_eval_rays_max(rays, x, y))
                    .max(pp_eval_rays_screen(long_rays, x, y))
            }
            Self::FlareStarburstFine {
                rays,
                near_rays,
                long_rays,
                soft_rays,
            } => {
                let main_add = (pp_eval_rays_max(rays, x, y) + pp_eval_rays_max(near_rays, x, y))
                    .clamp(0.0, 1.0);
                pp_flare_core(r, 0.034, 1.28, Some((0.120, 0.70)), 0.30, 0.18)
                    .max(main_add)
                    .max(pp_eval_rays_screen(long_rays, x, y))
                    .max(pp_eval_rays_max(soft_rays, x, y))
            }
            Self::FlareStarburstDust { rays, long_rays } => {
                const DUST_PTS: [[f32; 3]; 12] = [
                    [0.14, -0.29, 0.38],
                    [-0.25, -0.22, 0.30],
                    [0.40, 0.09, 0.24],
                    [-0.45, 0.20, 0.21],
                    [0.18, 0.49, 0.20],
                    [-0.10, -0.56, 0.17],
                    [0.57, -0.20, 0.14],
                    [-0.60, 0.04, 0.14],
                    [0.34, 0.34, 0.13],
                    [-0.36, -0.36, 0.13],
                    [0.05, 0.65, 0.10],
                    [-0.04, -0.70, 0.08],
                ];
                pp_flare_core(r, 0.022, 1.28, Some((0.065, 0.30)), 0.22, 0.18)
                    .max(pp_eval_rays_max(rays, x, y))
                    .max(pp_eval_rays_screen(long_rays, x, y))
                    .max(pp_satellites(x, y, &DUST_PTS, 0.016, 1.0))
            }
            Self::FlareEightRay {
                base_rays,
                near_rays,
                mid_rays,
                long_rays,
            } => pp_flare_core(r, 0.040, 1.28, Some((0.100, 0.56)), 0.34, 0.11)
                .max(pp_gaussian(r, 0.11) * 0.28)
                .max(pp_eval_rays_max(base_rays, x, y))
                .max(pp_eval_rays_max(near_rays, x, y))
                .max(pp_eval_rays_max(mid_rays, x, y))
                .max(pp_eval_rays_screen(long_rays, x, y)),
            Self::FlareStreakThin => {
                let xs = x + 0.17;
                let core = (pp_gaussian((xs * 0.52).hypot(y * 5.0), 0.11) * 0.46
                    + pp_gaussian((xs * 0.75).hypot(y * 6.0), 0.050) * 0.28)
                    .clamp(0.0, 1.0);
                let b = pp_horiz_band(xs, y, 0.014, 0.13, 0.26, 0.52, 0.23);
                let c = pp_gaussian(y, 0.014)
                    * pp_gaussian(x, 0.60)
                    * 0.10
                    * pp_smoothstep(0.04, 0.13, x.abs());
                let d = pp_gaussian(y, 0.048) * pp_gaussian(xs, 0.50) * 0.10;
                let e = pp_gaussian(xs, 0.050) * pp_gaussian(y, 0.024) * 0.17;
                let f = pp_coverage(pp_dist_box(x - 0.60, y, 0.050, 0.026), 0.010) * 0.30;
                core.max(b).max(c).max(d).max(e).max(f)
            }
            Self::FlareStreakWide => {
                let side_band = |offset: f32| -> f32 {
                    let band = pp_gaussian(y - offset, 0.014);
                    let near = band * pp_gaussian(x, 0.085) * 0.94;
                    let tail =
                        band * pp_gaussian(x, 0.36) * 0.65 * pp_smoothstep(0.015, 0.09, x.abs());
                    near.max(tail)
                };
                (pp_gaussian(r, 0.275) * 0.055)
                    .max(pp_gaussian(y, 0.058) * pp_gaussian(x, 0.234) * 0.50)
                    .max(pp_gaussian(y, 0.054) * pp_gaussian(x, 0.064) * 0.50)
                    .max(pp_power_glow(r, 0.95, 0.045, 1.59))
                    .max(pp_horiz_band(x, y, 0.056, 0.047, 0.32, 0.488, 0.40))
                    .max(side_band(0.020))
                    .max(side_band(-0.020))
                    .max((pp_gaussian(r, 0.024) * 1.10).clamp(0.0, 1.0))
            }
            Self::FlareStreakGlow => (pp_gaussian(r, 0.30) * 0.10)
                .max(pp_power_glow(r, 0.95, 0.12, 1.45))
                .max(pp_gaussian(r, 0.13) * 0.22)
                .max(pp_horiz_band(x, y, 0.009, 0.18, 0.72, 0.55, 0.14))
                .max((pp_gaussian(r, 0.025) * 1.24).clamp(0.0, 1.0))
                .max(pp_gaussian(r, 0.080) * 0.42)
                .max(pp_gaussian((x * 0.58).hypot(y * 1.9), 0.12) * 0.12),
            Self::FlareVerticalStreak => pp_centered_thin_streak(y, x),
            Self::FlareCrossbeam => (pp_gaussian(r, 0.171) * 0.14)
                .max(pp_power_glow(r, 0.95, 0.050, 1.80))
                .max(pp_power_glow(r, 0.95, 0.025, 0.85))
                .max(pp_horiz_band(x, y, 0.020, 0.044, 0.493, 0.422, 0.565))
                .max(pp_horiz_band(y, x, 0.008, 0.030, 1.05, 0.219, 0.338))
                .max((pp_gaussian(r, 0.030) * 1.06).clamp(0.0, 1.0))
                .max(pp_gaussian(r, 0.073) * 0.34),
            Self::FlareFourdot => {
                const PTS: [[f32; 3]; 4] = [
                    [0.055, 0.055, 0.92],
                    [-0.055, 0.055, 0.92],
                    [0.055, -0.055, 0.92],
                    [-0.055, -0.055, 0.92],
                ];
                (pp_gaussian(r, 0.29) * 0.25)
                    .max(pp_power_glow(r, 0.95, 0.090, 0.85))
                    .max(pp_gaussian(r, 0.075) * 0.50)
                    .max(pp_satellites(x, y, &PTS, 0.036, 1.22))
            }
            Self::FlareFourdotSoft => {
                const PTS: [[f32; 3]; 4] = [
                    [0.055, 0.055, 0.92],
                    [-0.055, 0.055, 0.92],
                    [0.055, -0.055, 0.92],
                    [-0.055, -0.055, 0.92],
                ];
                (pp_gaussian(r, 0.31) * 0.23)
                    .max(pp_power_glow(r, 0.95, 0.070, 0.85))
                    .max(pp_satellites(x, y, &PTS, 0.042, 0.76))
            }
            Self::FlareSixdot => {
                const PTS: [[f32; 3]; 6] = [
                    [-0.105, 0.055, 0.87],
                    [0.0, 0.055, 0.76],
                    [0.105, 0.055, 0.87],
                    [-0.105, -0.055, 0.87],
                    [0.0, -0.055, 0.76],
                    [0.105, -0.055, 0.87],
                ];
                (pp_gaussian(r, 0.29) * 0.25)
                    .max(pp_power_glow(r, 0.95, 0.045, 0.85))
                    .max(pp_satellites(x, y, &PTS, 0.030, 1.00))
            }
            Self::FlareRingStreak => (pp_gaussian(r, 0.032) * 1.28)
                .clamp(0.0, 1.0)
                .max(pp_ring(r, 0.43, 0.021, 0.70))
                .max(pp_gaussian(y, 0.010) * pp_gaussian(x, 0.56) * 0.66),
            Self::FlareRipple => (pp_gaussian(r, 0.032) * 1.28)
                .clamp(0.0, 1.0)
                .max(pp_ring(r, 0.20, 0.016, 0.75))
                .max(pp_ring(r, 0.40, 0.016, 0.54))
                .max(pp_ring(r, 0.60, 0.018, 0.37))
                .max(pp_ring(r, 0.78, 0.019, 0.24)),
            Self::FlareSpectral => (pp_gaussian(r, 0.032) * 1.28)
                .clamp(0.0, 1.0)
                .max(pp_ring(r, 0.16, 0.009, 0.78))
                .max(pp_ring(r, 0.23, 0.010, 0.63))
                .max(pp_ring(r, 0.31, 0.011, 0.50))
                .max(pp_ring(r, 0.40, 0.012, 0.39))
                .max(pp_ring(r, 0.50, 0.013, 0.29))
                .max(pp_ring(r, 0.62, 0.015, 0.20)),
            Self::FlareGlint => (pp_gaussian(r, 0.032) * 1.28)
                .clamp(0.0, 1.0)
                .max(pp_gaussian(y, 0.009) * pp_gaussian(x, 0.44))
                .max(pp_gaussian(x, 0.009) * pp_gaussian(y, 0.44))
                .max(
                    pp_gaussian((x + y) * FRAC_1_SQRT_2, 0.014)
                        * pp_gaussian((x - y) * FRAC_1_SQRT_2, 0.25)
                        * 0.42,
                )
                .max(
                    pp_gaussian((x - y) * FRAC_1_SQRT_2, 0.014)
                        * pp_gaussian((x + y) * FRAC_1_SQRT_2, 0.25)
                        * 0.42,
                ),
            Self::Spark => {
                // Crisp elongated spark: hot core + bright narrow horizontal streak + subtle vertical glint.
                let core = (pp_gaussian(r, 0.11) * 1.15).clamp(0.0, 1.0);
                let horiz = pp_gaussian(y, 0.045) * pp_gaussian(x, 0.56);
                let vert = pp_gaussian(x, 0.032) * pp_gaussian(y, 0.24) * 0.65;
                let tail = pp_gaussian(y, 0.09) * pp_gaussian(x, 0.72) * 0.32;
                core.max(horiz).max(vert).max(tail).clamp(0.0, 1.0)
            }
        }
    }
}
