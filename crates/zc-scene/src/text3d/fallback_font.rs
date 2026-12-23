use super::*;

pub(crate) fn fallback_glyph_contours(
    ch: char,
    curve_segments: u32,
) -> (Vec<(Vec<Vec2>, bool)>, f32) {
    let hw = 0.068_f32;
    let base_segs = (curve_segments as usize).clamp(4, 16);
    let quarter_segs = base_segs.max(8);
    let semi_segs = (base_segs * 2).max(12);
    let open_segs = (base_segs * 4).clamp(20, 48);
    let full_segs = (base_segs * 4).clamp(24, 64);
    let small_segs = (base_segs * 3).clamp(16, 40);
    let dot_segs = (base_segs * 3).clamp(16, 32);

    let mut out: Vec<(Vec<Vec2>, bool)> = Vec::new();
    let mut stroke_polys: Vec<(Vec<Vec2>, bool)> = Vec::new();

    let adv = match ch {
        ' ' => return (out, 0.36),
        'A' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.06, 0.0), (0.31, 0.96), (0.56, 0.0)],
                    &[(0.15, 0.32), (0.47, 0.32)],
                ],
                hw,
            );
            0.66
        }
        'B' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.04), (0.08, 0.96)], hw);
            let mut top_bowl = vec![(0.08, 0.96), (0.28, 0.96)];
            top_bowl.extend(arc_points(
                0.28, 0.73, 0.22, 0.23, FRAC_PI_2, -FRAC_PI_2, semi_segs,
            ));
            top_bowl.push((0.08, 0.50));
            push_stroke(&mut stroke_polys, &top_bowl, hw);

            let mut bot_bowl = vec![(0.08, 0.50), (0.30, 0.50)];
            bot_bowl.extend(arc_points(
                0.30, 0.27, 0.24, 0.23, FRAC_PI_2, -FRAC_PI_2, semi_segs,
            ));
            bot_bowl.push((0.08, 0.04));
            push_stroke(&mut stroke_polys, &bot_bowl, hw);
            0.66
        }
        'C' => {
            let pts = arc_points(0.33, 0.50, 0.25, 0.44, 0.18 * PI, 1.82 * PI, open_segs);
            push_stroke(&mut stroke_polys, &pts, hw);
            0.66
        }
        'D' => {
            let mut pts = vec![(0.09, 0.07), (0.26, 0.07)];
            pts.extend(arc_points(
                0.26, 0.50, 0.25, 0.43, -FRAC_PI_2, FRAC_PI_2, semi_segs,
            ));
            pts.push((0.09, 0.93));
            out.extend(closed_ring_glyph(&pts, hw));
            0.66
        }
        'E' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.52, 0.94), (0.10, 0.94), (0.10, 0.06), (0.52, 0.06)],
                    &[(0.10, 0.50), (0.44, 0.50)],
                ],
                hw,
            );
            0.62
        }
        'F' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.52, 0.94), (0.10, 0.94), (0.10, 0.0)],
                    &[(0.10, 0.50), (0.44, 0.50)],
                ],
                hw,
            );
            0.60
        }
        'G' => {
            let pts = arc_points(0.33, 0.50, 0.25, 0.44, 0.18 * PI, 1.84 * PI, open_segs);
            push_stroke(&mut stroke_polys, &pts, hw);
            push_stroke(
                &mut stroke_polys,
                &[(0.54, 0.18), (0.54, 0.46), (0.32, 0.46)],
                hw,
            );
            0.66
        }
        'H' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.10, 0.0), (0.10, 1.0)],
                    &[(0.52, 0.0), (0.52, 1.0)],
                    &[(0.10, 0.50), (0.52, 0.50)],
                ],
                hw,
            );
            0.66
        }
        'I' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.20, 0.0), (0.20, 1.0)],
                    &[(0.06, 0.94), (0.34, 0.94)],
                    &[(0.06, 0.06), (0.34, 0.06)],
                ],
                hw,
            );
            0.44
        }
        'J' => {
            let mut pts = vec![(0.46, 1.0), (0.46, 0.26)];
            pts.extend(arc_points(0.26, 0.26, 0.20, 0.20, 0.0, -PI, semi_segs));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.58
        }
        'K' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.10, 0.0), (0.10, 1.0)],
                    &[(0.54, 1.0), (0.12, 0.46), (0.56, 0.0)],
                ],
                hw,
            );
            0.66
        }
        'L' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.10, 1.0), (0.10, 0.06), (0.52, 0.06)]],
                hw,
            );
            0.60
        }
        'M' => {
            push_strokes(
                &mut stroke_polys,
                &[&[
                    (0.08, 0.0),
                    (0.08, 0.96),
                    (0.36, 0.34),
                    (0.64, 0.96),
                    (0.64, 0.0),
                ]],
                hw,
            );
            0.76
        }
        'N' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.10, 0.0), (0.10, 0.96), (0.52, 0.04), (0.52, 1.0)]],
                hw,
            );
            0.66
        }
        'O' => {
            let pts = ellipse_points(0.32, 0.50, 0.24, 0.44, full_segs);
            out.extend(closed_ring_glyph(&pts, hw));
            0.68
        }
        'P' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 0.94)], hw);
            let mut bowl = vec![(0.10, 0.94), (0.30, 0.94)];
            bowl.extend(arc_points(
                0.30, 0.70, 0.22, 0.24, FRAC_PI_2, -FRAC_PI_2, semi_segs,
            ));
            bowl.push((0.10, 0.46));
            push_stroke(&mut stroke_polys, &bowl, hw);
            0.64
        }
        'Q' => {
            let pts = ellipse_points(0.32, 0.50, 0.24, 0.44, full_segs);
            out.extend(closed_ring_glyph(&pts, hw));
            push_stroke(&mut stroke_polys, &[(0.38, 0.24), (0.58, 0.0)], hw);
            0.68
        }
        'R' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 0.94)], hw);
            let mut bowl = vec![(0.10, 0.94), (0.30, 0.94)];
            bowl.extend(arc_points(
                0.30, 0.71, 0.22, 0.23, FRAC_PI_2, -FRAC_PI_2, semi_segs,
            ));
            bowl.push((0.10, 0.48));
            push_stroke(&mut stroke_polys, &bowl, hw);
            push_stroke(&mut stroke_polys, &[(0.34, 0.48), (0.54, 0.0)], hw);
            0.66
        }
        'S' => {
            let mut pts = arc_points(0.30, 0.72, 0.22, 0.22, 0.15 * PI, 1.5 * PI, semi_segs);
            pts.extend(arc_points(
                0.30,
                0.28,
                0.22,
                0.22,
                0.5 * PI,
                -0.85 * PI,
                semi_segs,
            ));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.64
        }
        'T' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.04, 0.94), (0.56, 0.94)], &[(0.30, 0.94), (0.30, 0.0)]],
                hw,
            );
            0.62
        }
        'U' => {
            let mut pts = vec![(0.10, 1.0), (0.10, 0.28)];
            pts.extend(arc_points(0.32, 0.28, 0.22, 0.22, PI, TAU, semi_segs));
            pts.push((0.54, 1.0));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.66
        }
        'V' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 1.0), (0.31, 0.04), (0.56, 1.0)]],
                hw,
            );
            0.66
        }
        'W' => {
            push_strokes(
                &mut stroke_polys,
                &[&[
                    (0.06, 1.0),
                    (0.18, 0.04),
                    (0.36, 0.62),
                    (0.54, 0.04),
                    (0.66, 1.0),
                ]],
                hw,
            );
            0.76
        }
        'X' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.0), (0.54, 1.0)], &[(0.06, 1.0), (0.54, 0.0)]],
                hw,
            );
            0.64
        }
        'Y' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.06, 1.0), (0.30, 0.50), (0.54, 1.0)],
                    &[(0.30, 0.50), (0.30, 0.0)],
                ],
                hw,
            );
            0.64
        }
        'Z' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.94), (0.54, 0.94), (0.06, 0.06), (0.54, 0.06)]],
                hw,
            );
            0.64
        }
        // Lowercase a-z
        'a' => {
            let mut s1 = arc_points(0.29, 0.49, 0.19, 0.19, 0.85 * PI, 0.0, quarter_segs);
            s1.push((0.48, 0.0));
            push_stroke(&mut stroke_polys, &s1, hw);

            let mut s2 = vec![(0.48, 0.36), (0.24, 0.36)];
            s2.extend(arc_points(
                0.24,
                0.205,
                0.16,
                0.155,
                FRAC_PI_2,
                1.5 * PI,
                quarter_segs,
            ));
            s2.push((0.48, 0.05));
            push_stroke(&mut stroke_polys, &s2, hw);
            0.60
        }
        'b' => {
            let pts = ellipse_points(0.29, 0.34, 0.19, 0.29, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 1.0)], hw);
            0.60
        }
        'c' => {
            let pts = arc_points(0.29, 0.355, 0.21, 0.30, 0.20 * PI, 1.80 * PI, open_segs);
            push_stroke(&mut stroke_polys, &pts, hw);
            0.56
        }
        'd' => {
            let pts = ellipse_points(0.28, 0.34, 0.19, 0.29, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            push_stroke(&mut stroke_polys, &[(0.47, 0.0), (0.47, 1.0)], hw);
            0.60
        }
        'e' => {
            let bowl = arc_points(0.28, 0.355, 0.20, 0.295, 0.0, 1.78 * PI, open_segs);
            push_stroke(&mut stroke_polys, &bowl, hw);
            push_stroke(
                &mut stroke_polys,
                &[(0.08, 0.355), (0.48 + hw * 0.9, 0.355)],
                hw,
            );
            0.58
        }
        'f' => {
            let mut stem = arc_points(0.34, 0.81, 0.14, 0.14, 0.40 * PI, PI, quarter_segs);
            stem.push((0.20, 0.0));
            push_stroke(&mut stroke_polys, &stem, hw);
            push_stroke(&mut stroke_polys, &[(0.06, 0.64), (0.38, 0.64)], hw);
            0.46
        }
        'g' => {
            let pts = ellipse_points(0.28, 0.36, 0.19, 0.28, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            let mut tail = vec![(0.47, 0.66), (0.47, -0.06)];
            tail.extend(arc_points(
                0.32,
                -0.06,
                0.15,
                0.14,
                0.0,
                -0.85 * PI,
                quarter_segs,
            ));
            push_stroke(&mut stroke_polys, &tail, hw);
            0.60
        }
        'h' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 1.0)], hw);
            let mut arch = arc_points(0.29, 0.46, 0.19, 0.20, PI, 0.0, semi_segs);
            arch.push((0.48, 0.0));
            push_stroke(&mut stroke_polys, &arch, hw);
            0.60
        }
        'i' => {
            push_stroke(&mut stroke_polys, &[(0.16, 0.0), (0.16, 0.66)], hw);
            out.push(dot_contour(0.16, 0.88, 0.07, dot_segs));
            0.34
        }
        'j' => {
            let mut stem = vec![(0.24, 0.66), (0.24, -0.06)];
            stem.extend(arc_points(
                0.10,
                -0.06,
                0.14,
                0.14,
                0.0,
                -0.65 * PI,
                quarter_segs,
            ));
            push_stroke(&mut stroke_polys, &stem, hw);
            out.push(dot_contour(0.24, 0.88, 0.07, dot_segs));
            0.38
        }
        'k' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.10, 0.0), (0.10, 1.0)],
                    &[(0.48, 0.66), (0.12, 0.30), (0.50, 0.0)],
                ],
                hw,
            );
            0.58
        }
        'l' => {
            push_stroke(&mut stroke_polys, &[(0.16, 0.0), (0.16, 1.0)], hw);
            0.34
        }
        'm' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.0), (0.08, 0.68)], hw);
            let mut arch1 = arc_points(0.23, 0.50, 0.15, 0.16, PI, 0.0, quarter_segs);
            arch1.push((0.38, 0.0));
            push_stroke(&mut stroke_polys, &arch1, hw);
            let mut arch2 = arc_points(0.53, 0.50, 0.15, 0.16, PI, 0.0, quarter_segs);
            arch2.push((0.68, 0.0));
            push_stroke(&mut stroke_polys, &arch2, hw);
            0.78
        }
        'n' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 0.68)], hw);
            let mut arch = arc_points(0.29, 0.46, 0.19, 0.20, PI, 0.0, semi_segs);
            arch.push((0.48, 0.0));
            push_stroke(&mut stroke_polys, &arch, hw);
            0.60
        }
        'o' => {
            let pts = ellipse_points(0.29, 0.36, 0.21, 0.30, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            0.60
        }
        'p' => {
            let pts = ellipse_points(0.29, 0.36, 0.19, 0.29, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            push_stroke(&mut stroke_polys, &[(0.10, -0.22), (0.10, 0.68)], hw);
            0.60
        }
        'q' => {
            let pts = ellipse_points(0.28, 0.36, 0.19, 0.29, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            push_stroke(&mut stroke_polys, &[(0.47, -0.22), (0.47, 0.68)], hw);
            0.60
        }
        'r' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 0.68)], hw);
            let arch = arc_points(0.29, 0.47, 0.19, 0.19, PI, 0.35 * PI, quarter_segs);
            push_stroke(&mut stroke_polys, &arch, hw);
            0.46
        }
        's' => {
            let mut pts = arc_points(0.27, 0.505, 0.19, 0.155, 0.15 * PI, 1.5 * PI, semi_segs);
            pts.extend(arc_points(
                0.27,
                0.20,
                0.19,
                0.15,
                0.5 * PI,
                -0.85 * PI,
                semi_segs,
            ));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.56
        }
        't' => {
            let mut stem = vec![(0.20, 0.90), (0.20, 0.20)];
            stem.extend(arc_points(
                0.34,
                0.20,
                0.14,
                0.14,
                PI,
                1.5 * PI,
                quarter_segs,
            ));
            stem.push((0.42, 0.06));
            push_stroke(&mut stroke_polys, &stem, hw);
            push_stroke(&mut stroke_polys, &[(0.06, 0.64), (0.38, 0.64)], hw);
            0.46
        }
        'u' => {
            let mut bowl = vec![(0.10, 0.68), (0.10, 0.25)];
            bowl.extend(arc_points(0.29, 0.25, 0.19, 0.19, PI, TAU, semi_segs));
            push_stroke(&mut stroke_polys, &bowl, hw);
            push_stroke(&mut stroke_polys, &[(0.48, 0.68), (0.48, 0.0)], hw);
            0.60
        }
        'v' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.68), (0.28, 0.04), (0.50, 0.68)]],
                hw,
            );
            0.58
        }
        'w' => {
            push_strokes(
                &mut stroke_polys,
                &[&[
                    (0.06, 0.68),
                    (0.18, 0.04),
                    (0.34, 0.48),
                    (0.50, 0.04),
                    (0.62, 0.68),
                ]],
                hw,
            );
            0.70
        }
        'x' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.0), (0.48, 0.68)], &[(0.06, 0.68), (0.48, 0.0)]],
                hw,
            );
            0.56
        }
        'y' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.06, 0.68), (0.28, 0.10)],
                    &[(0.50, 0.68), (0.18, -0.22)],
                ],
                hw,
            );
            0.58
        }
        'z' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.64), (0.48, 0.64), (0.06, 0.06), (0.48, 0.06)]],
                hw,
            );
            0.56
        }
        // Digits 0-9
        '0' => {
            let pts = ellipse_points(0.30, 0.50, 0.22, 0.44, full_segs);
            out.extend(closed_ring_glyph(&pts, hw));
            push_stroke(&mut stroke_polys, &[(0.16, 0.24), (0.44, 0.76)], hw);
            0.64
        }
        '1' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.12, 0.78), (0.28, 0.94), (0.28, 0.0)],
                    &[(0.10, 0.06), (0.46, 0.06)],
                ],
                hw,
            );
            0.56
        }
        '2' => {
            let mut pts = arc_points(0.30, 0.74, 0.21, 0.20, 0.92 * PI, -0.08 * PI, semi_segs);
            pts.push((0.08, 0.06));
            pts.push((0.54, 0.06));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.64
        }
        '3' => {
            let top = arc_points(0.29, 0.73, 0.21, 0.21, 0.85 * PI, -0.5 * PI, semi_segs);
            push_stroke(&mut stroke_polys, &top, hw);
            let bot = arc_points(0.30, 0.29, 0.23, 0.23, 0.5 * PI, -0.85 * PI, semi_segs);
            push_stroke(&mut stroke_polys, &bot, hw);
            0.64
        }
        '4' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.42, 0.0), (0.42, 0.96), (0.06, 0.34), (0.56, 0.34)]],
                hw,
            );
            0.64
        }
        '5' => {
            let mut pts = vec![(0.50, 0.94), (0.10, 0.94), (0.10, 0.54), (0.28, 0.54)];
            pts.extend(arc_points(
                0.28,
                0.30,
                0.23,
                0.24,
                0.5 * PI,
                -0.82 * PI,
                semi_segs,
            ));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.64
        }
        '6' => {
            let pts = ellipse_points(0.30, 0.28, 0.21, 0.23, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            let mut upper = arc_points(0.34, 0.58, 0.24, 0.36, 0.32 * PI, PI, semi_segs);
            upper.push((0.10, 0.28));
            push_stroke(&mut stroke_polys, &upper, hw);
            0.64
        }
        '7' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.94), (0.54, 0.94), (0.22, 0.0)]],
                hw,
            );
            0.62
        }
        '8' => {
            let top = ellipse_points(0.30, 0.72, 0.19, 0.21, full_segs);
            let bot = ellipse_points(0.30, 0.28, 0.21, 0.23, full_segs);
            out.extend(closed_ring_glyph(&top, hw * 0.88));
            out.extend(closed_ring_glyph(&bot, hw * 0.88));
            0.64
        }
        '9' => {
            let pts = ellipse_points(0.30, 0.70, 0.21, 0.23, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            let mut lower = vec![(0.51, 0.70)];
            lower.extend(arc_points(
                0.27,
                0.42,
                0.24,
                0.36,
                0.0,
                -0.68 * PI,
                semi_segs,
            ));
            push_stroke(&mut stroke_polys, &lower, hw);
            0.64
        }
        // Punctuation & symbols
        '!' => {
            push_stroke(&mut stroke_polys, &[(0.16, 0.30), (0.16, 0.96)], hw);
            out.push(dot_contour(0.16, 0.09, 0.075, dot_segs));
            0.34
        }
        '"' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.12, 0.68), (0.12, 0.98)], &[(0.32, 0.68), (0.32, 0.98)]],
                hw,
            );
            0.46
        }
        '#' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.18, 0.06), (0.26, 0.94)],
                    &[(0.42, 0.06), (0.50, 0.94)],
                    &[(0.06, 0.34), (0.60, 0.34)],
                    &[(0.08, 0.66), (0.62, 0.66)],
                ],
                hw,
            );
            0.68
        }
        '$' => {
            let mut s_pts = arc_points(0.29, 0.70, 0.21, 0.20, 0.15 * PI, 1.5 * PI, semi_segs);
            s_pts.extend(arc_points(
                0.29,
                0.30,
                0.21,
                0.20,
                0.5 * PI,
                -0.85 * PI,
                semi_segs,
            ));
            push_stroke(&mut stroke_polys, &s_pts, hw);
            push_stroke(&mut stroke_polys, &[(0.29, 0.0), (0.29, 1.0)], hw);
            0.62
        }
        '%' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.06), (0.56, 0.94)], hw);
            out.extend(closed_ring_glyph(
                &ellipse_points(0.16, 0.80, 0.10, 0.12, small_segs),
                hw * 0.7,
            ));
            out.extend(closed_ring_glyph(
                &ellipse_points(0.48, 0.20, 0.10, 0.12, small_segs),
                hw * 0.7,
            ));
            0.68
        }
        '&' => {
            push_strokes(
                &mut stroke_polys,
                &[&[
                    (0.54, 0.04),
                    (0.14, 0.64),
                    (0.14, 0.84),
                    (0.28, 0.94),
                    (0.42, 0.84),
                    (0.42, 0.68),
                    (0.08, 0.32),
                    (0.08, 0.16),
                    (0.22, 0.05),
                    (0.40, 0.05),
                    (0.54, 0.36),
                ]],
                hw,
            );
            0.64
        }
        '\'' => {
            push_stroke(&mut stroke_polys, &[(0.14, 0.68), (0.14, 0.98)], hw);
            0.30
        }
        '(' => {
            let pts = arc_points(0.56, 0.50, 0.42, 0.62, 0.72 * PI, 1.28 * PI, semi_segs);
            push_stroke(&mut stroke_polys, &pts, hw);
            0.40
        }
        ')' => {
            let pts = arc_points(-0.14, 0.50, 0.42, 0.62, 0.28 * PI, -0.28 * PI, semi_segs);
            push_stroke(&mut stroke_polys, &pts, hw);
            0.40
        }
        '*' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.28, 0.36), (0.28, 0.92)],
                    &[(0.06, 0.50), (0.50, 0.78)],
                    &[(0.06, 0.78), (0.50, 0.50)],
                ],
                hw,
            );
            0.58
        }
        '+' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.50), (0.52, 0.50)], &[(0.29, 0.24), (0.29, 0.76)]],
                hw,
            );
            0.60
        }
        ',' => {
            push_stroke(&mut stroke_polys, &[(0.18, 0.14), (0.10, -0.10)], hw);
            0.32
        }
        '-' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.48), (0.44, 0.48)], hw);
            0.52
        }
        '.' => {
            out.push(dot_contour(0.16, 0.09, 0.08, dot_segs));
            0.32
        }
        '/' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.0), (0.46, 0.98)], hw);
            0.54
        }
        ':' => {
            out.push(dot_contour(0.16, 0.12, 0.075, dot_segs));
            out.push(dot_contour(0.16, 0.58, 0.075, dot_segs));
            0.34
        }
        ';' => {
            out.push(dot_contour(0.16, 0.58, 0.075, dot_segs));
            push_stroke(&mut stroke_polys, &[(0.18, 0.14), (0.10, -0.10)], hw);
            0.34
        }
        '<' => {
            push_stroke(
                &mut stroke_polys,
                &[(0.48, 0.80), (0.10, 0.50), (0.48, 0.20)],
                hw,
            );
            0.58
        }
        '=' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.62), (0.50, 0.62)], &[(0.06, 0.36), (0.50, 0.36)]],
                hw,
            );
            0.58
        }
        '>' => {
            push_stroke(
                &mut stroke_polys,
                &[(0.10, 0.80), (0.48, 0.50), (0.10, 0.20)],
                hw,
            );
            0.58
        }
        '?' => {
            let mut pts = arc_points(0.29, 0.74, 0.20, 0.20, 0.92 * PI, -0.25 * PI, semi_segs);
            pts.push((0.30, 0.46));
            pts.push((0.30, 0.30));
            push_stroke(&mut stroke_polys, &pts, hw);
            out.push(dot_contour(0.30, 0.09, 0.075, dot_segs));
            0.60
        }
        '@' => {
            let inner = ellipse_points(0.35, 0.48, 0.13, 0.17, small_segs);
            out.extend(closed_ring_glyph(&inner, hw * 0.75));
            let mut outer_c = vec![(0.50, 0.30), (0.50, 0.62)];
            outer_c.extend(arc_points(
                0.33,
                0.48,
                0.26,
                0.40,
                0.12 * PI,
                1.72 * PI,
                open_segs,
            ));
            push_stroke(&mut stroke_polys, &outer_c, hw);
            0.68
        }
        '[' => {
            push_stroke(
                &mut stroke_polys,
                &[(0.34, 0.96), (0.14, 0.96), (0.14, 0.04), (0.34, 0.04)],
                hw,
            );
            0.42
        }
        '\\' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.98), (0.46, 0.0)], hw);
            0.54
        }
        ']' => {
            push_stroke(
                &mut stroke_polys,
                &[(0.10, 0.96), (0.30, 0.96), (0.30, 0.04), (0.10, 0.04)],
                hw,
            );
            0.42
        }
        '^' => {
            push_stroke(
                &mut stroke_polys,
                &[(0.08, 0.66), (0.28, 0.96), (0.48, 0.66)],
                hw,
            );
            0.58
        }
        '_' => {
            push_stroke(&mut stroke_polys, &[(0.04, 0.04), (0.56, 0.04)], hw);
            0.60
        }
        '`' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.96), (0.24, 0.76)], hw);
            0.36
        }
        '{' => {
            push_stroke(
                &mut stroke_polys,
                &[
                    (0.36, 0.96),
                    (0.22, 0.92),
                    (0.20, 0.58),
                    (0.10, 0.50),
                    (0.20, 0.42),
                    (0.22, 0.08),
                    (0.36, 0.04),
                ],
                hw,
            );
            0.46
        }
        '|' => {
            push_stroke(&mut stroke_polys, &[(0.16, 0.0), (0.16, 1.0)], hw);
            0.34
        }
        '}' => {
            push_stroke(
                &mut stroke_polys,
                &[
                    (0.10, 0.96),
                    (0.24, 0.92),
                    (0.26, 0.58),
                    (0.36, 0.50),
                    (0.26, 0.42),
                    (0.24, 0.08),
                    (0.10, 0.04),
                ],
                hw,
            );
            0.46
        }
        '~' => {
            let pts: Vec<(f32, f32)> = (0..=semi_segs)
                .map(|i| {
                    let t = i as f32 / semi_segs as f32;
                    (0.06 + 0.46 * t, 0.48 + 0.11 * (t * TAU).sin())
                })
                .collect();
            push_stroke(&mut stroke_polys, &pts, hw);
            0.60
        }
        _ => {
            // Fallback tofu box for non-ASCII characters
            let pts = [(0.10, 0.10), (0.50, 0.10), (0.50, 0.90), (0.10, 0.90)];
            out.extend(closed_ring_glyph(&pts, hw * 0.85));
            0.62
        }
    };

    out.extend(stroke_polys);
    (out, adv)
}
