//! Headless drag-and-drop tests for project-media tiles across the real workspace UI.

use super::*;

use egui::{PointerButton, pos2, vec2};

struct HeadlessAppUi {
    app: ZoidCraftApp,
    ctx: egui::Context,
    frame: eframe::Frame,
    time_sec: f64,
}

impl HeadlessAppUi {
    fn new() -> Self {
        let ctx = egui::Context::default();
        install_cm3_fonts(&ctx);
        Self {
            app: make_headless_app_for_test(),
            ctx,
            frame: eframe::Frame::_new_kittest(),
            time_sec: 0.0,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.time_sec += 1.0 / 60.0;
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 748.0))),
            time: Some(self.time_sec),
            events,
            ..Default::default()
        };
        <ZoidCraftApp as eframe::App>::raw_input_hook(&mut self.app, &self.ctx, &mut raw);
        let mut output = self.ctx.run_ui(raw, |ui| {
            <ZoidCraftApp as eframe::App>::ui(&mut self.app, ui, &mut self.frame);
        });
        output.textures_delta.clear();
        output
    }

    fn press(&mut self, pos: Pos2) {
        self.frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }

    fn drag_to(&mut self, pos: Pos2) {
        self.frame(vec![egui::Event::PointerMoved(pos)]);
    }

    fn release(&mut self, pos: Pos2) {
        self.frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
}

fn collect_text_positions(shape: &egui::epaint::Shape, wanted: &str, out: &mut Vec<Pos2>) {
    match shape {
        egui::epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_text_positions(shape, wanted, out);
            }
        }
        egui::epaint::Shape::Text(text) if text.galley.job.text == wanted => {
            out.push(text.visual_bounding_rect().center());
        }
        _ => {}
    }
}

fn find_media_text_tile(output: &egui::FullOutput) -> Pos2 {
    let mut positions = Vec::new();
    for clipped in &output.shapes {
        collect_text_positions(&clipped.shape, "Text", &mut positions);
    }
    positions
        .into_iter()
        .find(|pos| pos.x < 390.0 && pos.y > 40.0)
        .expect("the Media tab Text tile label must be painted in the left sidebar")
}

fn video_row_center(app: &ZoidCraftApp, index: usize) -> Pos2 {
    let lanes = app
        .timeline
        .last_video_lanes_rect
        .expect("timeline lane geometry from the previous UI frame");
    let (y0, y1) = crate::ui::timeline::track_row_y_bounds(
        TrackKind::Video,
        index,
        app.timeline.video_track_height,
        lanes,
        app.timeline.video_scroll_y,
    );
    pos2(lanes.center().x, (y0 + y1) * 0.5)
}

fn video_row_boundary(app: &ZoidCraftApp, upper_index: usize) -> Pos2 {
    let lanes = app
        .timeline
        .last_video_lanes_rect
        .expect("timeline lane geometry from the previous UI frame");
    let (_, boundary) = crate::ui::timeline::track_row_y_bounds(
        TrackKind::Video,
        upper_index,
        app.timeline.video_track_height,
        lanes,
        app.timeline.video_scroll_y,
    );
    pos2(lanes.center().x, boundary)
}

fn drag_text_tile_to(ui: &mut HeadlessAppUi, target: Pos2) {
    ui.app.workspace.open_tab(SideTab::Media);
    let output = ui.frame(Vec::new());
    let tile = find_media_text_tile(&output);
    ui.press(tile);
    ui.drag_to(pos2((tile.x + target.x) * 0.5, (tile.y + target.y) * 0.5));
    ui.drag_to(target);
    ui.release(target);
    ui.frame(Vec::new());
}

fn video_clip_count(app: &ZoidCraftApp) -> usize {
    app.session
        .document()
        .video_tracks
        .iter()
        .map(|track| track.clips.len())
        .sum()
}

fn undo_once(app: &mut ZoidCraftApp) {
    if app.session.history.active_transaction_label() == Some("edit text") {
        app.session
            .cancel_transaction()
            .expect("cancel the empty focused-text inspector transaction");
    }
    let result = app
        .session
        .execute(Command::Undo)
        .expect("undo command executes");
    assert_eq!(
        result.get("undone").and_then(Value::as_bool),
        Some(true),
        "the drop must undo in exactly one command"
    );
}

#[test]
fn media_text_tile_drags_to_empty_boundary_occupied_and_viewport_with_single_undo() {
    let mut ui = HeadlessAppUi::new();
    ui.app
        .session
        .execute(Command::AddVideoTrack { name: None })
        .expect("add an empty V2 track for the empty-track drop case");
    // Layout and lane geometry are produced by the first real workspace frames.
    ui.frame(Vec::new());
    ui.frame(Vec::new());

    let base_tracks = ui.app.session.document().video_tracks.len();
    let base_clips = video_clip_count(&ui.app);

    // (a) Empty place on the existing empty track.
    let target = video_row_center(&ui.app, 1);
    drag_text_tile_to(&mut ui, target);
    assert_eq!(ui.app.session.document().video_tracks.len(), base_tracks);
    assert_eq!(video_clip_count(&ui.app), base_clips + 1);
    assert!(
        ui.app.session.document().video_tracks[1]
            .clips
            .iter()
            .any(|clip| clip.kind == "text_2d"),
        "the Text tile must land on the empty V2 row"
    );
    assert_eq!(ui.app.session.selection.clip_ids.len(), 1);
    assert!(ui.app.workspace.is_tab_shown(SideTab::Edit));
    undo_once(&mut ui.app);
    assert_eq!(ui.app.session.document().video_tracks.len(), base_tracks);
    assert_eq!(video_clip_count(&ui.app), base_clips);

    // (b) A track boundary creates a new track at that boundary.
    let target = video_row_boundary(&ui.app, 1);
    drag_text_tile_to(&mut ui, target);
    assert_eq!(
        ui.app.session.document().video_tracks.len(),
        base_tracks + 1,
        "boundary release must insert one track"
    );
    assert!(
        ui.app.session.document().video_tracks[1]
            .clips
            .iter()
            .any(|clip| clip.kind == "text_2d"),
        "boundary insertion must place the new Text clip in the inserted track"
    );
    undo_once(&mut ui.app);
    assert_eq!(ui.app.session.document().video_tracks.len(), base_tracks);
    assert_eq!(video_clip_count(&ui.app), base_clips);

    // (c) An occupied row never overwrites the default Scene clip: insertion escalates above it.
    // V1 may have been scrolled out of a low pane by the drops above.
    ui.app.timeline.video_scroll_y = 0.0;
    ui.frame(Vec::new());
    let mut target = video_row_center(&ui.app, 0);
    let lanes = ui
        .app
        .timeline
        .last_video_lanes_rect
        .expect("timeline lane geometry");
    let scene = ui.app.session.document().video_tracks[0].clips[0].clone();
    // The middle of the visible part of the clip, which starts at the left edge.
    let clip_px = crate::ui::timeline::frame_to_px(
        scene.start + scene.length,
        ui.app.session.document().fps,
        ui.app.timeline.zoom,
    ) - ui.app.timeline.scroll_x;
    target.x = lanes.left() + lanes.width().min(clip_px as f32) * 0.5;
    drag_text_tile_to(&mut ui, target);
    assert_eq!(
        ui.app.session.document().video_tracks.len(),
        base_tracks + 1,
        "occupied release must insert one track instead of overwriting; target {target:?}, \
         lanes {lanes:?}, clip {clip_px} px, row {} px, scroll {}, clips {}",
        ui.app.timeline.video_track_height,
        ui.app.timeline.video_scroll_y,
        video_clip_count(&ui.app)
    );
    assert_eq!(
        ui.app.session.document().video_tracks[0].clips.len(),
        1,
        "the original Scene clip must remain untouched on V1"
    );
    assert!(
        ui.app.session.document().video_tracks[1]
            .clips
            .iter()
            .any(|clip| clip.kind == "text_2d"),
        "the dropped Text clip must be on the inserted track directly above V1"
    );
    undo_once(&mut ui.app);
    assert_eq!(ui.app.session.document().video_tracks.len(), base_tracks);
    assert_eq!(video_clip_count(&ui.app), base_clips);

    // (d) The viewport creates a new top track at the playhead.
    ui.frame(Vec::new());
    let viewport_target = ui
        .app
        .last_canvas_rect
        .map(|rect| rect.center() + vec2(48.0, 24.0))
        .expect("viewport canvas geometry from the previous UI frame");
    drag_text_tile_to(&mut ui, viewport_target);
    assert_eq!(
        ui.app.session.document().video_tracks.len(),
        base_tracks + 1,
        "viewport release must insert one top track"
    );
    let top_index = ui.app.session.document().video_tracks.len() - 1;
    let clip = ui.app.session.document().video_tracks[top_index]
        .clips
        .iter()
        .find(|clip| clip.kind == "text_2d")
        .expect("viewport drop creates a Text clip on the new top track");
    assert_eq!(clip.start, ui.app.session.playback.current_frame.round());
    undo_once(&mut ui.app);
    assert_eq!(ui.app.session.document().video_tracks.len(), base_tracks);
    assert_eq!(video_clip_count(&ui.app), base_clips);
}
