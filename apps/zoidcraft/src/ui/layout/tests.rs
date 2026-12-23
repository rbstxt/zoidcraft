#![cfg(test)]

use super::*;

#[test]
pub(crate) fn elevator_rail_fits_all_tabs_at_900x600_and_hides_assets_in_core_mode() {
    // Full mode: 11 tabs + 1 menu button = 12 slots; at 900x600 lower rail height is 557px.
    let full_tabs = Cm3Workspace::visible_side_tabs(true);
    assert_eq!(full_tabs.len(), 11);
    assert!(full_tabs.contains(&SideTab::Assets));
    assert!(full_tabs.contains(&SideTab::About));
    assert!(full_tabs.contains(&SideTab::Settings));

    let slot_h_600 = Cm3Workspace::compute_elevator_slot_height(557.0, full_tabs.len());
    assert!(
        slot_h_600 * (full_tabs.len() + 1) as f32 <= 557.0,
        "all 12 rail slots (including About & Settings) must fit within 900x600 height: slot_h={slot_h_600}"
    );
    // At 1280x720 (rail height 677px), slots stay exact 50px.
    let slot_h_720 = Cm3Workspace::compute_elevator_slot_height(677.0, full_tabs.len());
    assert!((slot_h_720 - 50.0).abs() < 1e-3);

    // Core Mode (asset-manager disabled): Assets tab is hidden.
    let core_tabs = Cm3Workspace::visible_side_tabs(false);
    assert_eq!(core_tabs.len(), 10);
    assert!(!core_tabs.contains(&SideTab::Assets));
}

#[test]
pub(crate) fn responsive_900x600_workspace_keeps_sidebar_and_toolbars_visible() {
    let ctx = egui::Context::default();
    let mut ws = Cm3Workspace::new();
    let mut session = Session::new();
    let mut theme = Cm3Theme::default();

    // Enforce sensible minimum width at 900x600.
    let root_900 = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0));
    let (left_900, _sp, right_900) = ws.root_split.compute_rects(root_900);
    assert!(
        left_900.width() >= 270.0,
        "left sidebar must stay >= 270px at 900x600, got {}",
        left_900.width()
    );
    assert!(right_900.width() >= 580.0);

    // Render full workspace at 900x600 without panics or zero-size clipping.
    let raw = egui::RawInput {
        screen_rect: Some(root_900),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| {
        let _ = ws.show(
            ui,
            &mut session,
            &mut theme,
            |_ui, _r, _f, _s| {},
            |_ui, _r, _f, _s| {},
        );
    });
    out.textures_delta.clear();

    // Core Mode redirect: if Assets tab was active and asset-manager is disabled, switches away.
    ws.bars[0].active_tab = SideTab::Assets;
    let no_deps = std::collections::BTreeSet::new();
    session
        .plugins
        .disable("asset-manager", &no_deps)
        .expect("disable asset-manager");
    let raw2 = egui::RawInput {
        screen_rect: Some(root_900),
        ..Default::default()
    };
    let mut out2 = ctx.run_ui(raw2, |ui| {
        let _ = ws.show(
            ui,
            &mut session,
            &mut theme,
            |_ui, _r, _f, _s| {},
            |_ui, _r, _f, _s| {},
        );
    });
    out2.textures_delta.clear();
    assert_ne!(
        ws.bars[0].active_tab,
        SideTab::Assets,
        "disabling asset-manager must leave the Assets tab"
    );
}

#[test]
pub(crate) fn every_editor_layout_renders_with_theme_editor_open() {
    let ctx = egui::Context::default();
    let mut session = Session::new();
    let mut theme = Cm3Theme::default();
    let root = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
    for layout in EditorLayout::ALL {
        let mut ws = Cm3Workspace::new();
        ws.set_editor_layout(layout);
        ws.panels.theme_editor.open();
        let mut viewport = Rect::NOTHING;
        let mut timeline = Rect::NOTHING;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(root),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                let _ = ws.show(
                    ui,
                    &mut session,
                    &mut theme,
                    |_ui, r, _f, _s| viewport = r,
                    |_ui, r, _f, _s| timeline = r,
                );
            });
            out.textures_delta.clear();
        }
        assert!(
            viewport.width() > 300.0 && viewport.height() > 150.0,
            "{}: viewport {viewport:?}",
            layout.label()
        );
        assert!(
            timeline.width() > 300.0,
            "{}: timeline {timeline:?}",
            layout.label()
        );
        if layout.is_video_editor() && layout != EditorLayout::VideoEditorCentered2 {
            assert!(
                timeline.width() > 1100.0,
                "{}: timeline spans the window",
                layout.label()
            );
        }
        assert!(
            ws.panels
                .floating_windows
                .is_open(crate::ui::panels::THEME_EDITOR_WINDOW_ID)
        );
        assert_eq!(ws.bars[0].active_tab, SideTab::Media);
        if layout.has_right_sidebar() {
            assert_eq!(ws.bars[1].active_tab, SideTab::Objects);
            assert!(
                !ws.sidebar_tabs
                    .tabs(SidebarSide::Left, layout, true)
                    .contains(&SideTab::Objects)
            );
        }
    }
}

#[test]
pub(crate) fn settings_requests_switch_layout_and_reset() {
    let mut ws = Cm3Workspace::new();
    ws.panels
        .workspace_requests
        .push(WorkspaceRequest::Layout(EditorLayout::ClipmakerCentered));
    ws.apply_workspace_requests();
    assert_eq!(ws.editor_layout, EditorLayout::ClipmakerCentered);
    assert!(ws.root_split.ratio <= 0.24);
    ws.open_tab(SideTab::Effects);
    assert_eq!(ws.focused_side, SidebarSide::Right);
    assert!(ws.is_tab_shown(SideTab::Effects));

    ws.panels
        .workspace_requests
        .push(WorkspaceRequest::PanelSizing(2));
    ws.apply_workspace_requests();
    assert!((ws.right_split.ratio - 0.74).abs() < 1e-6);

    ws.panels
        .workspace_requests
        .push(WorkspaceRequest::ResetLayout);
    ws.apply_workspace_requests();
    assert_eq!(ws.editor_layout, EditorLayout::Clipmaker);
    assert_eq!(ws.sidebar_tabs, SidebarTabs::default());
    assert!((ws.root_split.ratio - 0.31).abs() < 1e-6);
    assert!(!ws.is_tab_shown(SideTab::Objects) || ws.bars[0].active_tab == SideTab::Objects);
}

#[test]
pub(crate) fn speed_pause_pill_fits_paused_label_without_clipping_at_900x600() {
    let ctx = egui::Context::default();
    super::super::theme::install_cm3_fonts(&ctx);
    let theme = Cm3Theme::default();
    let mut paused_w = 0.0_f32;
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        paused_w = ui
            .painter()
            .layout_no_wrap("Paused".to_owned(), theme.font(FONT_SMALL), theme.value())
            .size()
            .x;
    });
    out.textures_delta.clear();

    let compact_w = Cm3Workspace::compute_speed_pill_width(true, paused_w);
    let normal_w = Cm3Workspace::compute_speed_pill_width(false, paused_w);
    assert!(compact_w >= 80.0);
    assert!(normal_w >= 88.0);
    // Text starts at +6px and clips at right - 17px => available text span = width - 23px.
    assert!(
        paused_w + 2.0 <= compact_w - 23.0,
        "compact Speed/Pause pill ({compact_w}px) must fit full 'Paused' ({paused_w}px) + chevron without clipping 'd'"
    );
    // Verify full 3-group compact playback toolbar still fits inside 900x600 right pane (~617px inner).
    let left_w = 9.0 * 25.0 + 8.0 * 1.0;
    let center_w = 5.0 * 25.0 + 4.0 * 1.0;
    let right_w = (25.0 + 1.0 + 25.0) + (1.0 + compact_w + 1.0 + 50.0);
    let total_needed = 3.0 + left_w + 4.0 + center_w + 4.0 + right_w + 4.0;
    assert!(
        total_needed <= 617.0,
        "compact playback toolbar with widened Speed/Pause pill must fit 900x600: needed={total_needed}"
    );
}

#[test]
pub(crate) fn splitter_hitbox_is_8px_and_clamped_to_container() {
    let container = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 540.0));
    let h_split = SplitPanelState::new(0.35, SplitOrientation::Horizontal, 270.0, 420.0);
    let (_p0, split_rect, _p1) = h_split.compute_rects(container);
    assert!((split_rect.width() - SPLITTER_SIZE).abs() < 1e-3);
    let h_hit = compute_splitter_hitbox(split_rect, container, true);
    assert!(
        (h_hit.width() - SPLITTER_HITBOX_SIZE).abs() < 1e-3,
        "horizontal splitter hitbox must be 8px, got {}",
        h_hit.width()
    );
    assert!(h_hit.left() >= container.left() && h_hit.right() <= container.right());

    let v_split = SplitPanelState::new(0.65, SplitOrientation::Vertical, 120.0, 120.0);
    let (_vp0, v_split_rect, _vp1) = v_split.compute_rects(container);
    let v_hit = compute_splitter_hitbox(v_split_rect, container, false);
    assert!(
        (v_hit.height() - SPLITTER_HITBOX_SIZE).abs() < 1e-3,
        "vertical splitter hitbox must be 8px, got {}",
        v_hit.height()
    );
    assert!(v_hit.top() >= container.top() && v_hit.bottom() <= container.bottom());
}

#[test]
pub(crate) fn playback_toolbar_fits_all_controls_at_800x540_and_min_pane_width() {
    let ctx = egui::Context::default();
    super::super::theme::install_cm3_fonts(&ctx);
    let theme = Cm3Theme::default();
    let mut paused_small = 0.0_f32;
    let mut paused_compact = 0.0_f32;
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        paused_small = ui
            .painter()
            .layout_no_wrap("Paused".to_owned(), theme.font(FONT_SMALL), theme.value())
            .size()
            .x;
        paused_compact = ui
            .painter()
            .layout_no_wrap("Paused".to_owned(), theme.font(FONT_COMPACT), theme.value())
            .size()
            .x;
    });
    out.textures_delta.clear();

    // Check both 800x540 default right pane (inner ~525px) and min_pane_1=420px (inner 418px).
    for inner_w in [525.0_f32, 418.0_f32] {
        let m =
            Cm3Workspace::compute_playback_toolbar_metrics(inner_w, paused_small, paused_compact);
        let left_w = 9.0 * m.btn_size + 8.0 * m.btn_gap;
        let center_w = 5.0 * m.btn_size + 4.0 * m.btn_gap;
        let right_w = (m.btn_size + m.btn_gap + m.btn_size)
            + (m.pill_gap + m.speed_dd_w + m.pill_gap + m.q_w);
        let total_needed =
            m.edge_pad + left_w + m.group_gap + center_w + m.group_gap + right_w + m.right_pad;
        assert!(
            total_needed <= inner_w,
            "all playback controls (Graph, Paused, Full) must fit inside inner_w={inner_w}: needed={total_needed}"
        );
        let text_span = m.speed_dd_w - m.pill_left_inset - m.pill_chevron_reserve;
        assert!(
            paused_compact <= text_span + 0.5,
            "Paused label ({paused_compact}px) must fit inside pill text span ({text_span}px) at inner_w={inner_w}"
        );
    }
}

#[test]
pub(crate) fn vertical_sidebar_splitter_1px_drag_tracks_smoothly_without_snap() {
    let ctx = egui::Context::default();
    let mut ws = Cm3Workspace::new();
    let mut session = Session::new();
    let mut theme = Cm3Theme::default();
    let root_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));

    // Frame 0: establish initial layout and place pointer far to the right (x=800),
    // reproducing the exact pre-click jump condition that used to snap sidebar to 271px.
    let mut raw0 = egui::RawInput {
        screen_rect: Some(root_rect),
        ..Default::default()
    };
    raw0.events
        .push(egui::Event::PointerMoved(Pos2::new(800.0, 360.0)));
    let mut out0 = ctx.run_ui(raw0, |ui| {
        let _ = ws.show(
            ui,
            &mut session,
            &mut theme,
            |_ui, _r, _f, _s| {},
            |_ui, _r, _f, _s| {},
        );
    });
    out0.textures_delta.clear();

    let (initial_left, initial_split, _initial_right) = ws.root_split.compute_rects(root_rect);
    let initial_w = initial_left.width();
    let split_x = initial_split.center().x;
    assert!(
        (initial_w - 395.0).abs() <= 2.0,
        "expected initial sidebar width ~395px at 1280px, got {initial_w}"
    );

    // Frame 1: pointer jumps from x=800 to the splitter border and presses primary button.
    let mut raw1 = egui::RawInput {
        screen_rect: Some(root_rect),
        ..Default::default()
    };
    raw1.events
        .push(egui::Event::PointerMoved(Pos2::new(split_x, 360.0)));
    raw1.events.push(egui::Event::PointerButton {
        pos: Pos2::new(split_x, 360.0),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    let mut out1 = ctx.run_ui(raw1, |ui| {
        let _ = ws.show(
            ui,
            &mut session,
            &mut theme,
            |_ui, _r, _f, _s| {},
            |_ui, _r, _f, _s| {},
        );
    });
    out1.textures_delta.clear();

    let (after_press_left, _, _) = ws.root_split.compute_rects(root_rect);
    assert!(
        (after_press_left.width() - initial_w).abs() <= 1.0,
        "pressing splitter after cursor jump must NOT snap sidebar width: initial={initial_w}, after_press={}",
        after_press_left.width()
    );

    // Frame 2: drag right by exactly 1px.
    let mut raw2 = egui::RawInput {
        screen_rect: Some(root_rect),
        ..Default::default()
    };
    raw2.events
        .push(egui::Event::PointerMoved(Pos2::new(split_x + 1.0, 360.0)));
    let mut out2 = ctx.run_ui(raw2, |ui| {
        let _ = ws.show(
            ui,
            &mut session,
            &mut theme,
            |_ui, _r, _f, _s| {},
            |_ui, _r, _f, _s| {},
        );
    });
    out2.textures_delta.clear();

    let (after_1px_left, _, _) = ws.root_split.compute_rects(root_rect);
    assert!(
        (after_1px_left.width() - (initial_w + 1.0)).abs() <= 1.0,
        "1px drag on vertical splitter must move smoothly from {initial_w} to ~{}, got {}",
        initial_w + 1.0,
        after_1px_left.width()
    );

    // Frame 3: release pointer and verify responsive min sidebar width >= 300px at >= 1000px.
    let mut raw3 = egui::RawInput {
        screen_rect: Some(root_rect),
        ..Default::default()
    };
    raw3.events.push(egui::Event::PointerButton {
        pos: Pos2::new(split_x + 1.0, 360.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut out3 = ctx.run_ui(raw3, |ui| {
        let _ = ws.show(
            ui,
            &mut session,
            &mut theme,
            |_ui, _r, _f, _s| {},
            |_ui, _r, _f, _s| {},
        );
    });
    out3.textures_delta.clear();

    assert_eq!(Cm3Workspace::compute_root_min_sidebar_width(1440.0), 300.0);
    assert_eq!(Cm3Workspace::compute_root_min_sidebar_width(1000.0), 300.0);
    assert_eq!(Cm3Workspace::compute_root_min_sidebar_width(800.0), 270.0);
}

#[test]
pub(crate) fn horizontal_viewport_timeline_splitter_drags_down_and_up_without_ruler_conflict() {
    let ctx = egui::Context::default();
    let mut ws = Cm3Workspace::new();
    let mut session = Session::new();
    let mut theme = Cm3Theme::default();
    let root_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));

    // Frame 0: initial layout with pointer up near viewport top (y=80).
    let mut raw0 = egui::RawInput {
        screen_rect: Some(root_rect),
        ..Default::default()
    };
    raw0.events
        .push(egui::Event::PointerMoved(Pos2::new(800.0, 80.0)));
    let mut timeline_rect_seen = Rect::NOTHING;
    let mut out0 = ctx.run_ui(raw0, |ui| {
        let _ = ws.show(
            ui,
            &mut session,
            &mut theme,
            |vp_ui, vp_r, _f, _s| {
                // Simulate viewport full-rect click_and_drag widget to ensure it does not steal splitter hitbox.
                let _ = vp_ui.interact(vp_r, Id::unique("test_vp_drag"), Sense::click_and_drag());
            },
            |_tl_ui, tl_r, _f, _s| {
                timeline_rect_seen = tl_r;
            },
        );
    });
    out0.textures_delta.clear();

    let (_left, _root_sp, right_rect) = ws.root_split.compute_rects(root_rect);
    let (init_vp, init_h_split, _init_bot) = ws.right_split.compute_rects(right_rect);
    let h_hit = compute_splitter_hitbox(init_h_split, right_rect, false);
    assert!(
        h_hit.bottom() + 35.0 < timeline_rect_seen.top(),
        "horizontal splitter 8px hitbox (bottom={}) must sit cleanly on viewport/toolbar seam well above timeline ruler (top={})",
        h_hit.bottom(),
        timeline_rect_seen.top()
    );

    let init_vp_h = init_vp.height();
    let grab_x = right_rect.center().x;
    // Grab inside the 8px hitbox slightly into the viewport side (1.5px above the 3px gap)
    // to prove post-pane splitter registration wins over viewport click_and_drag.
    let grab_y = init_h_split.top() - 1.5;

    // Frame 1: press on horizontal splitter after cursor jump from y=80.
    let mut raw1 = egui::RawInput {
        screen_rect: Some(root_rect),
        ..Default::default()
    };
    raw1.events
        .push(egui::Event::PointerMoved(Pos2::new(grab_x, grab_y)));
    raw1.events.push(egui::Event::PointerButton {
        pos: Pos2::new(grab_x, grab_y),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    let mut out1 = ctx.run_ui(raw1, |ui| {
        let _ = ws.show(
            ui,
            &mut session,
            &mut theme,
            |vp_ui, vp_r, _f, _s| {
                let _ = vp_ui.interact(vp_r, Id::unique("test_vp_drag"), Sense::click_and_drag());
            },
            |_tl_ui, _tl_r, _f, _s| {},
        );
    });
    out1.textures_delta.clear();

    let (vp_after_press, _, _) = ws.right_split.compute_rects(right_rect);
    assert!(
        (vp_after_press.height() - init_vp_h).abs() <= 1.0,
        "pressing horizontal splitter must not jump viewport height: init={init_vp_h}, after_press={}",
        vp_after_press.height()
    );

    // Frame 2: drag DOWN by +40px.
    let mut raw2 = egui::RawInput {
        screen_rect: Some(root_rect),
        ..Default::default()
    };
    raw2.events
        .push(egui::Event::PointerMoved(Pos2::new(grab_x, grab_y + 40.0)));
    let mut out2 = ctx.run_ui(raw2, |ui| {
        let _ = ws.show(
            ui,
            &mut session,
            &mut theme,
            |vp_ui, vp_r, _f, _s| {
                let _ = vp_ui.interact(vp_r, Id::unique("test_vp_drag"), Sense::click_and_drag());
            },
            |_tl_ui, _tl_r, _f, _s| {},
        );
    });
    out2.textures_delta.clear();

    let (vp_after_down, _, _) = ws.right_split.compute_rects(right_rect);
    assert!(
        (vp_after_down.height() - (init_vp_h + 40.0)).abs() <= 1.5,
        "dragging horizontal splitter down +40px must grow viewport to ~{}, got {}",
        init_vp_h + 40.0,
        vp_after_down.height()
    );

    // Frame 3: drag BACK UP by -60px (net -20px from start).
    let mut raw3 = egui::RawInput {
        screen_rect: Some(root_rect),
        ..Default::default()
    };
    raw3.events
        .push(egui::Event::PointerMoved(Pos2::new(grab_x, grab_y - 20.0)));
    let mut out3 = ctx.run_ui(raw3, |ui| {
        let _ = ws.show(
            ui,
            &mut session,
            &mut theme,
            |vp_ui, vp_r, _f, _s| {
                let _ = vp_ui.interact(vp_r, Id::unique("test_vp_drag"), Sense::click_and_drag());
            },
            |_tl_ui, _tl_r, _f, _s| {},
        );
    });
    out3.textures_delta.clear();

    let (vp_after_up, _, _) = ws.right_split.compute_rects(right_rect);
    assert!(
        (vp_after_up.height() - (init_vp_h - 20.0)).abs() <= 1.5,
        "dragging horizontal splitter back up -60px must move viewport to ~{}, got {}",
        init_vp_h - 20.0,
        vp_after_up.height()
    );
}

#[test]
pub(crate) fn player_plus_defaults_to_caching_every_frame_without_dropping() {
    let state = PlayerPlusState::default();
    assert!(
        !state.drop_frames,
        "PlayerPlusState must default drop_frames to false so RAM preview caches every frame cleanly"
    );
}
