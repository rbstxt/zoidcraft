use super::*;

/// Exact CM3 visual splitter gap (`3 px`).
pub const SPLITTER_SIZE: f32 = 3.0;

/// Invisible pointer hover/drag hitbox thickness for split panel dividers (`8 px`).
pub const SPLITTER_HITBOX_SIZE: f32 = 8.0;

pub(crate) const HALF_SPLITTER: f32 = SPLITTER_SIZE * 0.5;

/// Computes the `8 px` invisible pointer hover/drag hitbox centered on `split_rect`
/// and clamped strictly inside `container`.
#[must_use]
pub fn compute_splitter_hitbox(split_rect: Rect, container: Rect, horiz: bool) -> Rect {
    let half_hit = SPLITTER_HITBOX_SIZE * 0.5;
    if horiz {
        let cx = split_rect.center().x;
        Rect::from_min_max(
            Pos2::new((cx - half_hit).max(container.left()), split_rect.top()),
            Pos2::new((cx + half_hit).min(container.right()), split_rect.bottom()),
        )
    } else {
        let cy = split_rect.center().y;
        Rect::from_min_max(
            Pos2::new(split_rect.left(), (cy - half_hit).max(container.top())),
            Pos2::new(split_rect.right(), (cy + half_hit).min(container.bottom())),
        )
    }
}

/// Split orientation matching Spec 01 §1.1 (`Vertical = 0`, `Horizontal = 1`, `Auto = -1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitOrientation {
    /// Top (`Pane 0`) over Bottom (`Pane 1`), cursor `ns-resize`.
    Vertical,
    /// Left (`Pane 0`) beside Right (`Pane 1`), cursor `ew-resize`.
    Horizontal,
    /// Chooses `Horizontal` when `width > height`, else `Vertical`.
    Auto,
}

/// Persistent ratio and minimum-size constraints for one binary Split Panel node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitPanelState {
    pub ratio: f32,
    pub orientation: SplitOrientation,
    pub min_pane_0: f32,
    pub min_pane_1: f32,
}

impl SplitPanelState {
    #[must_use]
    pub const fn new(
        ratio: f32,
        orientation: SplitOrientation,
        min_pane_0: f32,
        min_pane_1: f32,
    ) -> Self {
        Self {
            ratio,
            orientation,
            min_pane_0,
            min_pane_1,
        }
    }

    #[must_use]
    pub fn resolved_horizontal(&self, rect: Rect) -> bool {
        match self.orientation {
            SplitOrientation::Horizontal => true,
            SplitOrientation::Vertical => false,
            SplitOrientation::Auto => rect.width() > rect.height(),
        }
    }

    /// Computes `(pane_0_rect, splitter_rect, pane_1_rect)` using exact Spec 01 §1.1 math
    /// and clamping precedence (`Pane 1`'s minimum wins if container shrinks below sum),
    /// strictly guarding tiny containers against inverted rects.
    #[must_use]
    pub fn compute_rects(&self, container: Rect) -> (Rect, Rect, Rect) {
        let container = snap_rect(container);
        let horiz = self.resolved_horizontal(container);
        let extent = if horiz {
            container.width().max(0.0)
        } else {
            container.height().max(0.0)
        };
        let split_w = SPLITTER_SIZE.min(extent).round();
        let half_split = split_w * 0.5;
        let r = self.ratio.clamp(0.0, 1.0);
        let max_start = (extent - split_w).max(0.0);

        let mut split_start = (extent * r - half_split).round().clamp(0.0, max_start);
        let mut split_end = split_start + split_w;

        // Clamping precedence (Spec 01 §1.1):
        // 1) Clamp split_start >= min_pane_0 (shifting split_end = split_start + split_w)
        let min0 = self.min_pane_0.round();
        let min1 = self.min_pane_1.round();
        if split_start < min0 {
            split_start = min0.min(max_start).max(0.0);
            split_end = (split_start + split_w).min(extent);
        }
        // 2) Clamp extent - split_end >= min_pane_1 (Pane 1's minimum wins)
        if extent - split_end < min1 {
            split_end = (extent - min1).round().clamp(split_w, extent);
            split_start = (split_end - split_w).max(0.0);
        }
        // Final integer-snapped non-inversion invariant: 0 <= split_start <= split_end <= extent
        split_start = split_start.round().clamp(0.0, max_start);
        split_end = (split_start + split_w).clamp(split_start, extent);

        if horiz {
            let x0 = container.left();
            let p0 = Rect::from_min_max(
                Pos2::new(x0, container.top()),
                Pos2::new(x0 + split_start, container.bottom()),
            );
            let split = Rect::from_min_max(
                Pos2::new(x0 + split_start, container.top()),
                Pos2::new(x0 + split_end, container.bottom()),
            );
            let p1 = Rect::from_min_max(
                Pos2::new(x0 + split_end, container.top()),
                container.right_bottom(),
            );
            (p0, split, p1)
        } else {
            let y0 = container.top();
            let p0 = Rect::from_min_max(
                Pos2::new(container.left(), y0),
                Pos2::new(container.right(), y0 + split_start),
            );
            let split = Rect::from_min_max(
                Pos2::new(container.left(), y0 + split_start),
                Pos2::new(container.right(), y0 + split_end),
            );
            let p1 = Rect::from_min_max(
                Pos2::new(container.left(), y0 + split_end),
                container.right_bottom(),
            );
            (p0, split, p1)
        }
    }
}

/// Per-drag anchor stored in egui temp memory so dragging a splitter tracks exact pointer
/// displacement from `press_origin` with zero Frame-1 `drag_delta()` snap and zero drift.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SplitDragAnchor {
    pub(crate) origin_axis: f32,
    pub(crate) start_p0_extent: f32,
}

pub(crate) fn update_split_ratio_from_anchor(
    rect: Rect,
    horiz: bool,
    state: &mut SplitPanelState,
    anchor: SplitDragAnchor,
    cur_axis: f32,
) -> bool {
    let extent = if horiz {
        rect.width().max(1.0)
    } else {
        rect.height().max(1.0)
    };
    let max_p0 = (extent - state.min_pane_1 - SPLITTER_SIZE).max(0.0);
    let min_p0 = state.min_pane_0.min(max_p0);
    let new_p0 = (anchor.start_p0_extent + (cur_axis - anchor.origin_axis)).clamp(min_p0, max_p0);
    let new_ratio = ((new_p0 + HALF_SPLITTER) / extent).clamp(0.0, 1.0);
    if (state.ratio - new_ratio).abs() > 1e-6 {
        state.ratio = new_ratio;
        true
    } else {
        false
    }
}

pub(crate) fn handle_split_drag_response(
    ui: &Ui,
    anchor_id: Id,
    rect: Rect,
    horiz: bool,
    p0: Rect,
    state: &mut SplitPanelState,
    resp: &egui::Response,
) -> bool {
    if !resp.dragged() {
        ui.ctx()
            .data_mut(|d| d.remove_temp::<SplitDragAnchor>(anchor_id));
        return false;
    }

    let cur_p0_extent = if horiz { p0.width() } else { p0.height() };
    let (press_origin, interact_pos) = ui
        .ctx()
        .input(|i| (i.pointer.press_origin(), i.pointer.interact_pos()));

    let anchor = if resp.drag_started() {
        press_origin.or(interact_pos).map(|origin| {
            let a = SplitDragAnchor {
                origin_axis: if horiz { origin.x } else { origin.y },
                start_p0_extent: cur_p0_extent,
            };
            ui.ctx().data_mut(|d| d.insert_temp(anchor_id, a));
            a
        })
    } else {
        ui.ctx()
            .data(|d| d.get_temp::<SplitDragAnchor>(anchor_id))
            .or_else(|| {
                let origin = press_origin.or(interact_pos)?;
                let a = SplitDragAnchor {
                    origin_axis: if horiz { origin.x } else { origin.y },
                    start_p0_extent: cur_p0_extent,
                };
                ui.ctx().data_mut(|d| d.insert_temp(anchor_id, a));
                Some(a)
            })
    };

    if let (Some(anchor), Some(pos)) = (anchor, interact_pos) {
        let cur_axis = if horiz { pos.x } else { pos.y };
        update_split_ratio_from_anchor(rect, horiz, state, anchor, cur_axis)
    } else if !resp.drag_started() {
        // Fallback when pointer position is unavailable: apply incremental delta only after frame 0
        // so a pre-click cursor jump can never snap the pane to its minimum extent.
        let extent = if horiz {
            rect.width().max(1.0)
        } else {
            rect.height().max(1.0)
        };
        let delta = if horiz {
            resp.drag_delta().x
        } else {
            resp.drag_delta().y
        };
        let max_p0 = (extent - state.min_pane_1 - SPLITTER_SIZE).max(0.0);
        let min_p0 = state.min_pane_0.min(max_p0);
        let new_p0 = (cur_p0_extent + delta).clamp(min_p0, max_p0);
        let new_ratio = ((new_p0 + HALF_SPLITTER) / extent).clamp(0.0, 1.0);
        if (state.ratio - new_ratio).abs() > 1e-6 {
            state.ratio = new_ratio;
            true
        } else {
            false
        }
    } else {
        false
    }
}

pub(crate) fn paint_splitter_bar(
    ui: &Ui,
    split_rect: Rect,
    horiz: bool,
    hovered: bool,
    dragged: bool,
) {
    ui.painter()
        .rect_filled(split_rect, CornerRadius::ZERO, VOID_BLACK);
    if hovered || dragged {
        let line_color = if dragged {
            BORDER_OPTION_ACTIVE
        } else {
            BORDER_BUTTON_HOVER
        };
        if horiz {
            let lx = split_rect.center().x.floor();
            paint_crisp_rect_filled(
                ui.painter(),
                Rect::from_min_max(
                    Pos2::new(lx, split_rect.top()),
                    Pos2::new(lx + 1.0, split_rect.bottom()),
                ),
                line_color,
            );
        } else {
            let ly = split_rect.center().y.floor();
            paint_crisp_rect_filled(
                ui.painter(),
                Rect::from_min_max(
                    Pos2::new(split_rect.left(), ly),
                    Pos2::new(split_rect.right(), ly + 1.0),
                ),
                line_color,
            );
        }
    }
}

/// Applies any active splitter drag BEFORE laying out child panes (zero-lag resize),
/// returning `(pane_0_rect, pane_1_rect)`. Must be paired with [`finish_split_panel`]
/// after both panes are drawn so the `8 px` splitter hitbox sits above child panes on the
/// same layer and never loses hover/drag to adjacent scrollbars or canvas regions.
pub(crate) fn pre_layout_split_panel(
    ui: &Ui,
    id: Id,
    rect: Rect,
    state: &mut SplitPanelState,
) -> (Rect, Rect) {
    let splitter_id = id.with("splitter");
    let anchor_id = splitter_id.with("drag_anchor");
    let horiz = state.resolved_horizontal(rect);
    if ui.ctx().is_being_dragged(splitter_id)
        && let Some(anchor) = ui.ctx().data(|d| d.get_temp::<SplitDragAnchor>(anchor_id))
        && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
    {
        let cur_axis = if horiz { pos.x } else { pos.y };
        let _ = update_split_ratio_from_anchor(rect, horiz, state, anchor, cur_axis);
    }
    let (p0, _split, p1) = state.compute_rects(rect);
    (p0, p1)
}

/// Registers the `8 px` splitter hover/drag hitbox AFTER child panes have been drawn
/// and paints the `3 px` divider + crisp `1 px` hover/active line.
pub(crate) fn finish_split_panel(ui: &mut Ui, id: Id, rect: Rect, state: &mut SplitPanelState) {
    let splitter_id = id.with("splitter");
    let anchor_id = splitter_id.with("drag_anchor");
    let horiz = state.resolved_horizontal(rect);
    let (p0, split_rect, _p1) = state.compute_rects(rect);
    let hit_rect = compute_splitter_hitbox(split_rect, rect, horiz);

    let resp = ui
        .interact(hit_rect, splitter_id, Sense::drag())
        .on_hover_cursor(if horiz {
            CursorIcon::ResizeHorizontal
        } else {
            CursorIcon::ResizeVertical
        });
    if handle_split_drag_response(ui, anchor_id, rect, horiz, p0, state, &resp) {
        ui.ctx().request_repaint();
    }

    let (_p0, new_split_rect, _p1) = state.compute_rects(rect);
    paint_splitter_bar(ui, new_split_rect, horiz, resp.hovered(), resp.dragged());
}

/// Draws and handles dragging for a CM3 Split Panel bar (`8 px` invisible hover/drag hitbox
/// with crisp `1 px` hover/active line over the `3 px` visual gap), returning `(pane_0_rect, pane_1_rect)`.
pub fn begin_split_panel(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    state: &mut SplitPanelState,
) -> (Rect, Rect) {
    let splitter_id = id.with("splitter");
    let anchor_id = splitter_id.with("drag_anchor");
    let horiz = state.resolved_horizontal(rect);
    let (p0, split_rect, _p1) = state.compute_rects(rect);
    let hit_rect = compute_splitter_hitbox(split_rect, rect, horiz);

    let resp = ui
        .interact(hit_rect, splitter_id, Sense::drag())
        .on_hover_cursor(if horiz {
            CursorIcon::ResizeHorizontal
        } else {
            CursorIcon::ResizeVertical
        });
    let _ = handle_split_drag_response(ui, anchor_id, rect, horiz, p0, state, &resp);

    // Recompute rects AFTER updating ratio and paint splitter at its live zero-lag position.
    let (p0, new_split_rect, p1) = state.compute_rects(rect);
    paint_splitter_bar(ui, new_split_rect, horiz, resp.hovered(), resp.dragged());
    (p0, p1)
}

/// Renders one clipped child pane returned by [`begin_split_panel`].
pub fn show_split_pane(
    ui: &mut Ui,
    id: Id,
    pane_rect: Rect,
    draw_pane: impl FnOnce(&mut Ui, Rect),
) {
    ui.scope_builder(UiBuilder::new().max_rect(pane_rect).id_salt(id), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(pane_rect));
        draw_pane(ui, pane_rect);
    });
}

/// Renders a recursive binary CM3 Split Panel with a draggable `3 px` splitter bar.
#[allow(dead_code)]
pub fn show_split_panel(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    state: &mut SplitPanelState,
    draw_pane_0: impl FnOnce(&mut Ui, Rect),
    draw_pane_1: impl FnOnce(&mut Ui, Rect),
) {
    let (p0, p1) = begin_split_panel(ui, id, rect, state);
    show_split_pane(ui, id.with("pane0"), p0, draw_pane_0);
    show_split_pane(ui, id.with("pane1"), p1, draw_pane_1);
}
