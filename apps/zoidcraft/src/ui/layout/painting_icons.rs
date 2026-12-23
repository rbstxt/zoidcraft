use super::*;

/// Rounds a rectangle's edges to exact integer logical pixels while preserving non-inversion.
#[inline]
pub(crate) fn snap_rect(rect: Rect) -> Rect {
    let min_x = rect.min.x.round();
    let min_y = rect.min.y.round();
    let max_x = rect.max.x.round().max(min_x);
    let max_y = rect.max.y.round().max(min_y);
    Rect::from_min_max(Pos2::new(min_x, min_y), Pos2::new(max_x, max_y))
}

/// Appends an unfeathered integer-snapped solid quad into `mesh`.
#[inline]
pub(crate) fn push_crisp_quad(mesh: &mut Mesh, rect: Rect, color: Color32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let idx = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), color);
    mesh.colored_vertex(rect.right_top(), color);
    mesh.colored_vertex(rect.right_bottom(), color);
    mesh.colored_vertex(rect.left_bottom(), color);
    mesh.add_triangle(idx, idx + 1, idx + 2);
    mesh.add_triangle(idx, idx + 2, idx + 3);
}

/// Paints an exact unfeathered filled rectangle via raw triangle mesh (zero epaint feathering).
#[inline]
pub(crate) fn paint_crisp_rect_filled(painter: &Painter, rect: Rect, color: Color32) {
    let r = snap_rect(rect);
    if r.width() <= 0.0 || r.height() <= 0.0 {
        return;
    }
    let mut mesh = Mesh::default();
    push_crisp_quad(&mut mesh, r, color);
    painter.add(Shape::mesh(mesh));
}

/// Paints a razor-sharp 1px border using 4 integer-snapped unfeathered edge quads inside `rect`.
#[inline]
pub(crate) fn paint_panel_border(painter: &Painter, rect: Rect, color: Color32) {
    let r = snap_rect(rect);
    if r.width() < 1.0 || r.height() < 1.0 {
        return;
    }
    let mut mesh = Mesh::default();
    let top_max_y = (r.min.y + 1.0).min(r.max.y);
    let bot_min_y = (r.max.y - 1.0).max(top_max_y);
    // Top 1px strip
    push_crisp_quad(
        &mut mesh,
        Rect::from_min_max(r.min, Pos2::new(r.max.x, top_max_y)),
        color,
    );
    // Bottom 1px strip (when height > 1px)
    if bot_min_y < r.max.y {
        push_crisp_quad(
            &mut mesh,
            Rect::from_min_max(Pos2::new(r.min.x, bot_min_y), r.max),
            color,
        );
    }
    // Left & right 1px strips between top and bottom (non-overlapping corners)
    if top_max_y < bot_min_y {
        let left_max_x = (r.min.x + 1.0).min(r.max.x);
        push_crisp_quad(
            &mut mesh,
            Rect::from_min_max(
                Pos2::new(r.min.x, top_max_y),
                Pos2::new(left_max_x, bot_min_y),
            ),
            color,
        );
        let right_min_x = (r.max.x - 1.0).max(left_max_x);
        if right_min_x < r.max.x {
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_max(
                    Pos2::new(right_min_x, top_max_y),
                    Pos2::new(r.max.x, bot_min_y),
                ),
                color,
            );
        }
    }
    if !mesh.vertices.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

/// Paints a solid fountain-pen nib icon pointing bottom-left (Zoidium L5 Shape/Pen tool).
pub(crate) fn paint_shape_pen_icon(painter: &Painter, rect: Rect, color: Color32) {
    let side = rect.width().min(rect.height()).max(1.0);
    let r = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let pt = |nx: f32, ny: f32| Pos2::new(r.left() + r.width() * nx, r.top() + r.height() * ny);
    let nib = vec![
        pt(0.16, 0.84),
        pt(0.28, 0.38),
        pt(0.66, 0.05),
        pt(0.95, 0.34),
        pt(0.62, 0.72),
    ];
    painter.add(Shape::convex_polygon(nib, color, Stroke::NONE));
}

/// Paints an outlined fountain-pen nib with solid center dot and tip slit (Zoidium L6 Bezier Pen tool).
pub(crate) fn paint_bezier_pen_icon(painter: &Painter, rect: Rect, color: Color32) {
    let side = rect.width().min(rect.height()).max(1.0);
    let r = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let pt = |nx: f32, ny: f32| Pos2::new(r.left() + r.width() * nx, r.top() + r.height() * ny);
    let stroke = Stroke::new((side * 0.072).clamp(1.3, 1.8), color);
    let nib = vec![
        pt(0.19, 0.81),
        pt(0.31, 0.39),
        pt(0.66, 0.08),
        pt(0.92, 0.34),
        pt(0.60, 0.69),
    ];
    painter.add(Shape::closed_line(nib, stroke));
    let center = pt(0.51, 0.44);
    painter.circle_filled(center, side * 0.125, color);
    painter.line_segment([pt(0.19, 0.81), pt(0.45, 0.51)], stroke);
}

/// Paints a compact solid diagonal pencil icon pointing bottom-left (Zoidium L7 Freehand Draw tool).
pub(crate) fn paint_draw_pencil_icon(painter: &Painter, rect: Rect, color: Color32) {
    let side = rect.width().min(rect.height()).max(1.0);
    let r = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let pt = |nx: f32, ny: f32| Pos2::new(r.left() + r.width() * nx, r.top() + r.height() * ny);
    let dp = |s: f32, w: f32| pt(0.16 + s + w, 0.84 - s + w);
    let hw = 0.095;
    let tip = vec![dp(0.0, 0.0), dp(0.16, -hw), dp(0.16, hw)];
    painter.add(Shape::convex_polygon(tip, color, Stroke::NONE));
    let shaft = vec![dp(0.15, -hw), dp(0.58, -hw), dp(0.58, hw), dp(0.15, hw)];
    painter.add(Shape::convex_polygon(shaft, color, Stroke::NONE));
}

/// Paints a crisp procedural motion-path trajectory icon (spline + 4x4 square endpoints + hollow center node).
pub(crate) fn paint_motion_path_icon(painter: &Painter, rect: Rect, color: Color32) {
    let side = rect.width().min(rect.height()).max(1.0);
    let r = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let pt = |nx: f32, ny: f32| Pos2::new(r.left() + r.width() * nx, r.top() + r.height() * ny);
    let sw = (side * 0.048).clamp(1.1, 1.35);
    let stroke = Stroke::new(sw, color);
    let mut curve = Vec::with_capacity(13);
    for i in 0..=12 {
        let t = i as f32 / 12.0;
        let inv = 1.0 - t;
        let x = inv * inv * inv * 0.20
            + 3.0 * inv * inv * t * 0.26
            + 3.0 * inv * t * t * 0.78
            + t * t * t * 0.84;
        let y = inv * inv * inv * 0.76
            + 3.0 * inv * inv * t * 0.34
            + 3.0 * inv * t * t * 0.66
            + t * t * t * 0.24;
        curve.push(pt(x, y));
    }
    painter.add(Shape::line(curve, stroke));
    let sq_size = Vec2::splat((side * 0.16).round().max(3.0));
    painter.rect_filled(
        Rect::from_center_size(pt(0.20, 0.76), sq_size),
        CornerRadius::ZERO,
        color,
    );
    painter.rect_filled(
        Rect::from_center_size(pt(0.84, 0.24), sq_size),
        CornerRadius::ZERO,
        color,
    );
    // epaint circle_stroke draws outside `radius`, so 0.075*25 + 1.2 ≈ 3.1px outer radius (6x6 ring).
    painter.circle_stroke(pt(0.50, 0.50), side * 0.075, stroke);
}
