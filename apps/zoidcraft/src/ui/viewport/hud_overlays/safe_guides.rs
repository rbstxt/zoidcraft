use super::*;

/// Action Safe (90%), Title Safe (80%), Center Crosshair, and Rule of Thirds geometry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SafeGuidesGeometry {
    pub action_safe: Rect,
    pub title_safe: Rect,
    pub thirds_x: [f32; 2],
    pub thirds_y: [f32; 2],
    pub center: Pos2,
}

/// Computes standard broadcast Safe Guides geometry inside `canvas_rect`.
#[must_use]
pub fn compute_safe_guides(canvas_rect: Rect) -> SafeGuidesGeometry {
    let center = canvas_rect.center();
    let action_safe = Rect::from_center_size(center, canvas_rect.size() * 0.90);
    let title_safe = Rect::from_center_size(center, canvas_rect.size() * 0.80);
    let thirds_x = [
        canvas_rect.left() + canvas_rect.width() / 3.0,
        canvas_rect.left() + canvas_rect.width() * (2.0 / 3.0),
    ];
    let thirds_y = [
        canvas_rect.top() + canvas_rect.height() / 3.0,
        canvas_rect.top() + canvas_rect.height() * (2.0 / 3.0),
    ];
    SafeGuidesGeometry {
        action_safe,
        title_safe,
        thirds_x,
        thirds_y,
        center,
    }
}

pub(crate) fn paint_safe_guides(
    painter: &egui::Painter,
    canvas_rect: Rect,
    guides: SafeGuideOptions,
) {
    let g = compute_safe_guides(canvas_rect);
    let thirds_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x88, 0xc0, 0xd0, 90));
    let action_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xe5, 0xe9, 0xf0, 115));
    let title_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xeb, 0xcb, 0x8b, 130));
    let cross_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xe5, 0xe9, 0xf0, 150));

    // Rule of Thirds grid.
    if guides.rule_of_thirds {
        for x in g.thirds_x {
            painter.line_segment(
                [pos2(x, canvas_rect.top()), pos2(x, canvas_rect.bottom())],
                thirds_stroke,
            );
        }
        for y in g.thirds_y {
            painter.line_segment(
                [pos2(canvas_rect.left(), y), pos2(canvas_rect.right(), y)],
                thirds_stroke,
            );
        }
    }

    // Action Safe (90%) rectangle — label placed at bottom-left clear of the top-left HUD bar.
    if guides.action_safe {
        painter.rect_stroke(
            g.action_safe,
            CornerRadius::ZERO,
            action_stroke,
            StrokeKind::Inside,
        );
        if canvas_rect.width() >= 220.0 && canvas_rect.height() >= 120.0 {
            painter.text(
                pos2(g.action_safe.left() + 4.0, g.action_safe.bottom() - 2.0),
                Align2::LEFT_BOTTOM,
                "90%",
                FontId::monospace(9.5),
                Color32::from_rgba_unmultiplied(0xe5, 0xe9, 0xf0, 165),
            );
        }
    }

    // Title Safe (80%) rectangle — label placed at bottom-left clear of the top-left HUD bar.
    if guides.title_safe {
        painter.rect_stroke(
            g.title_safe,
            CornerRadius::ZERO,
            title_stroke,
            StrokeKind::Inside,
        );
        if canvas_rect.width() >= 220.0 && canvas_rect.height() >= 120.0 {
            painter.text(
                pos2(g.title_safe.left() + 4.0, g.title_safe.bottom() - 2.0),
                Align2::LEFT_BOTTOM,
                "80%",
                FontId::monospace(9.5),
                Color32::from_rgba_unmultiplied(0xeb, 0xcb, 0x8b, 175),
            );
        }
    }

    // Center crosshair.
    if guides.center_crosshair {
        let cr = 10.0;
        painter.line_segment(
            [
                pos2(g.center.x - cr, g.center.y),
                pos2(g.center.x + cr, g.center.y),
            ],
            cross_stroke,
        );
        painter.line_segment(
            [
                pos2(g.center.x, g.center.y - cr),
                pos2(g.center.x, g.center.y + cr),
            ],
            cross_stroke,
        );
        painter.circle_stroke(g.center, 3.0, cross_stroke);
    }
}
