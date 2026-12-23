use super::*;

pub(super) fn stroke_polyline(pts: &[(f32, f32)], half_w: f32) -> Vec<Vec2> {
    let mut vecs: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &(x, y) in pts {
        let p = Vec2::new(x, y);
        if vecs
            .last()
            .is_none_or(|&last| p.distance_squared(last) > 1e-8)
        {
            vecs.push(p);
        }
    }
    let n = vecs.len();
    if n < 2 {
        return Vec::new();
    }

    let mut seg_left = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let d = (vecs[i + 1] - vecs[i]).normalize_or_zero();
        seg_left.push(Vec2::new(-d.y, d.x));
    }

    let mut left_side = Vec::with_capacity(n);
    let mut right_side = Vec::with_capacity(n);

    for i in 0..n {
        let offset = if i == 0 {
            seg_left[0] * half_w
        } else if i == n - 1 {
            seg_left[n - 2] * half_w
        } else {
            let n0 = seg_left[i - 1];
            let n1 = seg_left[i];
            let sum = n0 + n1;
            if sum.length_squared() > 1e-6 {
                let avg = sum.normalize();
                let scale = (1.0 / avg.dot(n1).max(0.45)).min(2.0);
                avg * (half_w * scale)
            } else {
                n1 * half_w
            }
        };
        left_side.push(vecs[i] + offset);
        right_side.push(vecs[i] - offset);
    }

    let mut poly = Vec::with_capacity(n * 2);
    poly.extend(right_side);
    poly.extend(left_side.into_iter().rev());
    if signed_area_2d(&poly) < 0.0 {
        poly.reverse();
    }
    poly
}

pub(super) fn closed_ring_glyph(pts: &[(f32, f32)], half_w: f32) -> Vec<(Vec<Vec2>, bool)> {
    let mut ring: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &(x, y) in pts {
        let p = Vec2::new(x, y);
        if ring
            .last()
            .is_none_or(|&last| p.distance_squared(last) > 1e-8)
        {
            ring.push(p);
        }
    }
    while ring.len() >= 2 && ring[0].distance_squared(*ring.last().unwrap_or(&ring[0])) <= 1e-8 {
        ring.pop();
    }
    let n = ring.len();
    if n < 3 {
        return Vec::new();
    }
    if signed_area_2d(&ring) < 0.0 {
        ring.reverse();
    }

    let mut edge_out = Vec::with_capacity(n);
    for i in 0..n {
        let d = (ring[(i + 1) % n] - ring[i]).normalize_or_zero();
        edge_out.push(Vec2::new(d.y, -d.x));
    }

    let mut outer = Vec::with_capacity(n);
    let mut inner = Vec::with_capacity(n);
    for i in 0..n {
        let n0 = edge_out[(i + n - 1) % n];
        let n1 = edge_out[i];
        let sum = n0 + n1;
        let miter = if sum.length_squared() > 1e-6 {
            let avg = sum.normalize();
            let scale = (1.0 / avg.dot(n1).max(0.45)).min(2.0);
            avg * (half_w * scale)
        } else {
            n1 * half_w
        };
        outer.push(ring[i] + miter);
        inner.push(ring[i] - miter);
    }
    if signed_area_2d(&outer) < 0.0 {
        outer.reverse();
    }
    inner.reverse();
    if signed_area_2d(&inner) > 0.0 {
        inner.reverse();
    }
    vec![(outer, false), (inner, true)]
}

pub(super) fn arc_points(
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    start_rad: f32,
    end_rad: f32,
    segs: usize,
) -> Vec<(f32, f32)> {
    let steps = segs.max(2);
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let a = start_rad + (end_rad - start_rad) * t;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

pub(super) fn ellipse_points(cx: f32, cy: f32, rx: f32, ry: f32, segs: usize) -> Vec<(f32, f32)> {
    (0..segs)
        .map(|i| {
            let a = (i as f32 / segs as f32) * TAU;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

pub(super) fn dot_contour(cx: f32, cy: f32, r: f32, segs: usize) -> (Vec<Vec2>, bool) {
    let n = segs.max(8);
    let pts = (0..n)
        .map(|i| {
            let a = (i as f32 / n as f32) * TAU;
            Vec2::new(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    (pts, false)
}

pub(super) fn push_stroke(out: &mut Vec<(Vec<Vec2>, bool)>, pts: &[(f32, f32)], hw: f32) {
    let p = stroke_polyline(pts, hw);
    if p.len() >= 3 {
        out.push((p, false));
    }
}

pub(super) fn push_strokes(out: &mut Vec<(Vec<Vec2>, bool)>, strokes: &[&[(f32, f32)]], hw: f32) {
    for s in strokes {
        push_stroke(out, s, hw);
    }
}
