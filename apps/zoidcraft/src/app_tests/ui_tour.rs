//! Headless full-application UI screenshot tour.
//!
//! This harness drives the real [`ZoidCraftApp`] through egui input frames, rasterizes the
//! resulting paint jobs with `egui-wgpu` on an offscreen software-GPU target, and writes PNGs
//! for CI artifact inspection. It is ignored by default because it intentionally performs real
//! GPU rendering and is run by the dedicated `ui-tour` CI job.

use super::practical_intro::{PracticalIntroScene, build_practical_intro_session};
use super::*;

use std::collections::BTreeSet;

use egui::{pos2, vec2};
use zc_color::Rgb;
use zc_render::{GpuContext, readback_rgba8_with_staging};

const TOUR_WIDTH: u32 = 1280;
const TOUR_HEIGHT: u32 = 748;
const WIDE_WIDTH: u32 = 1920;
const WIDE_HEIGHT: u32 = 1080;
const PREVIEW_WAIT: Duration = Duration::from_secs(60);
const LIGHT_THEME_ID: &str = "user:ui-tour-light";

fn tour_output_dir() -> PathBuf {
    std::env::var_os("ZOIDCRAFT_UI_TOUR_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-tour"),
        PathBuf::from,
    )
}

fn headless_render_state() -> Result<egui_wgpu::RenderState, String> {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.power_preference = wgpu::PowerPreference::LowPower;
    setup.native_adapter_selector = Some(Arc::new(|adapters, _surface| {
        adapters
            .iter()
            .find(|adapter| adapter.get_info().device_type == wgpu::DeviceType::Cpu)
            .or_else(|| adapters.first())
            .cloned()
            .ok_or_else(|| "no wgpu adapters available for the UI tour".to_owned())
    }));
    let config = egui_wgpu::WgpuConfiguration {
        wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup),
        ..Default::default()
    };
    let instance = pollster::block_on(config.wgpu_setup.new_instance());
    pollster::block_on(egui_wgpu::RenderState::create(
        &config,
        &instance,
        None,
        egui_wgpu::RendererOptions::PREDICTABLE,
    ))
    .map_err(|err| format!("failed to create headless egui-wgpu render state: {err}"))
}

fn key_events(key: Key) -> Vec<egui::Event> {
    let modifiers = egui::Modifiers::NONE;
    vec![
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        },
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        },
    ]
}

fn click_events(pos: Pos2) -> Vec<egui::Event> {
    let modifiers = egui::Modifiers::NONE;
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers,
        },
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers,
        },
    ]
}

struct UiTourHarness {
    app: ZoidCraftApp,
    ctx: egui::Context,
    frame: eframe::Frame,
    render_state: egui_wgpu::RenderState,
    gpu: GpuContext,
    target: RenderTarget,
    width: u32,
    height: u32,
    time_sec: f64,
    frame_index: u64,
    staging: Option<(wgpu::Buffer, u64)>,
    out_dir: PathBuf,
}

impl UiTourHarness {
    fn new(width: u32, height: u32, out_dir: PathBuf) -> Result<Self, String> {
        let render_state = headless_render_state()?;
        let gpu = GpuContext::from_shared(
            Arc::new(render_state.device.clone()),
            Arc::new(render_state.queue.clone()),
        );
        let target = RenderTarget::new(
            &gpu,
            width,
            height,
            render_state.target_format,
            Some("zoidcraft ui tour screenshot"),
        )
        .map_err(|err| format!("failed to allocate UI tour target: {err}"))?;
        let ctx = egui::Context::default();
        install_cm3_fonts(&ctx);
        let mut app = make_headless_app_for_test();
        app.renderer = Some(ViewportGpuPresenter::from_eframe(
            render_state.clone(),
            &ctx,
        ));
        Ok(Self {
            app,
            ctx,
            frame: eframe::Frame::_new_kittest(),
            render_state,
            gpu,
            target,
            width,
            height,
            time_sec: 0.0,
            frame_index: 0,
            staging: None,
            out_dir,
        })
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        if (width, height) == (self.width, self.height) {
            return Ok(());
        }
        self.width = width;
        self.height = height;
        self.target = RenderTarget::new(
            &self.gpu,
            width,
            height,
            self.render_state.target_format,
            Some("zoidcraft ui tour screenshot"),
        )
        .map_err(|err| format!("failed to resize UI tour target: {err}"))?;
        self.staging = None;
        Ok(())
    }

    fn render_frame(&mut self, events: Vec<egui::Event>) -> Result<(), String> {
        self.render_frame_with_output(events).map(|_| ())
    }

    fn render_frame_with_output(
        &mut self,
        mut events: Vec<egui::Event>,
    ) -> Result<egui::FullOutput, String> {
        self.frame_index += 1;
        self.time_sec += 1.0 / 60.0;
        if events.is_empty() {
            events.push(egui::Event::PointerMoved(pos2(
                self.width as f32 - 2.0,
                self.height as f32 - 2.0,
            )));
        }
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(self.width as f32, self.height as f32),
            )),
            time: Some(self.time_sec),
            events,
            ..Default::default()
        };
        <ZoidCraftApp as eframe::App>::raw_input_hook(&mut self.app, &self.ctx, &mut raw);
        let mut output = self.ctx.run_ui(raw, |ui| {
            <ZoidCraftApp as eframe::App>::ui(&mut self.app, ui, &mut self.frame);
        });
        let pixels_per_point = 1.0;
        let paint_jobs = self.ctx.tessellate(output.shapes.clone(), pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.width, self.height],
            pixels_per_point,
        };
        let device = &self.render_state.device;
        let queue = &self.render_state.queue;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("zoidcraft ui tour egui encoder"),
        });
        let user_command_buffers = {
            let mut renderer = self.render_state.renderer.write();
            for (texture_id, deltas) in output.textures_delta.set.drain() {
                for delta in deltas {
                    renderer.update_texture(device, queue, texture_id, &delta);
                }
            }
            renderer.update_buffers(device, queue, &mut encoder, &paint_jobs, &screen)
        };
        {
            let render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("zoidcraft ui tour egui pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(CLEAR_BG_RGBA[0]),
                            g: f64::from(CLEAR_BG_RGBA[1]),
                            b: f64::from(CLEAR_BG_RGBA[2]),
                            a: f64::from(CLEAR_BG_RGBA[3]),
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                multiview_mask: None,
                occlusion_query_set: None,
            });
            let mut render_pass = render_pass.forget_lifetime();
            self.render_state
                .renderer
                .read()
                .render(&mut render_pass, &paint_jobs, &screen);
        }
        queue.submit(
            user_command_buffers
                .into_iter()
                .chain(std::iter::once(encoder.finish())),
        );
        {
            let mut renderer = self.render_state.renderer.write();
            for texture_id in output.textures_delta.free.drain() {
                renderer.free_texture(&texture_id);
            }
        }
        Ok(output)
    }

    /// The viewport picture is rendered on another thread; keeps the UI running until it is shown.
    fn wait_for_preview(&mut self, name: &str) -> Result<(), String> {
        let deadline = Instant::now() + PREVIEW_WAIT;
        while self.app.viewport_needs_update()
            || !self
                .app
                .renderer
                .as_ref()
                .is_some_and(ViewportGpuPresenter::is_up_to_date)
        {
            if Instant::now() > deadline {
                return Err(format!("the viewport did not finish rendering for {name}"));
            }
            std::thread::sleep(Duration::from_millis(5));
            self.render_frame(Vec::new())?;
        }
        // One more pass, so that the interface has drawn the picture it was just given.
        self.render_frame(Vec::new())
    }

    fn write_current_target(&mut self, name: &str) -> Result<(), String> {
        let mut pixels = Vec::new();
        readback_rgba8_with_staging(&self.gpu, &self.target, &mut self.staging, &mut pixels)
            .map_err(|err| format!("failed to read back {name}: {err}"))?;
        let png = zc_render::encode_png(&pixels, self.width, self.height)
            .map_err(|err| format!("failed to encode {name}: {err}"))?;
        fs::write(self.out_dir.join(name), png)
            .map_err(|err| format!("failed to write {name}: {err}"))?;
        Ok(())
    }

    fn capture_current(&mut self, name: &str) -> Result<(), String> {
        self.write_current_target(name)
    }

    fn capture(&mut self, name: &str, settle_frames: usize) -> Result<(), String> {
        for _ in 0..settle_frames.max(1) {
            self.render_frame(Vec::new())?;
        }
        self.wait_for_preview(name)?;
        self.write_current_target(name)
    }

    fn capture_both(&mut self, base: &str, settle_frames: usize) -> Result<(), String> {
        self.resize(TOUR_WIDTH, TOUR_HEIGHT)?;
        self.capture(
            &format!("{base}-{TOUR_WIDTH}x{TOUR_HEIGHT}.png"),
            settle_frames,
        )?;
        self.resize(WIDE_WIDTH, WIDE_HEIGHT)?;
        self.capture(
            &format!("{base}-{WIDE_WIDTH}x{WIDE_HEIGHT}.png"),
            settle_frames,
        )
    }

    fn tap_key(&mut self, key: Key) -> Result<(), String> {
        self.render_frame(key_events(key))
    }

    fn click_at(&mut self, pos: Pos2) -> Result<(), String> {
        self.render_frame(click_events(pos))
    }

    fn press_at(&mut self, pos: Pos2) -> Result<(), String> {
        self.render_frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ])
    }

    fn drag_to(&mut self, pos: Pos2) -> Result<(), String> {
        self.render_frame(vec![egui::Event::PointerMoved(pos)])
    }

    fn release_at(&mut self, pos: Pos2) -> Result<(), String> {
        self.render_frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ])
    }

    fn clear_transient_ui(&mut self) {
        self.app.workspace.panels.add_effect_open = false;
        self.app.workspace.panels.add_object_open = false;
        self.app.workspace.panels.add_effect_picker.query.clear();
        self.app.graph_editor.open = false;
        self.app.workspace.graph_open = false;
        self.app.workspace.maximized_panel = None;
        self.app.workspace.viewport_draw_tool = None;
        self.app.viewport.active_draw_tool = None;
        self.app.viewport.pen_draft = None;
        self.app.viewport.clear_path_vertex_selection();
        self.app
            .workspace
            .panels
            .floating_windows
            .close(crate::ui::panels::THEME_EDITOR_WINDOW_ID);
    }

    fn open_tab(&mut self, tab: SideTab) {
        self.clear_transient_ui();
        self.app.workspace.open_tab(tab);
    }

    fn clear_subselection(&mut self) {
        self.app.session.selection.clear_objects_3d();
        self.app.session.selection.clear_effects();
        self.app.session.selection.clear_keyframes();
    }

    fn select_clip(&mut self, clip_id: &str, kind: &str) {
        self.clear_subselection();
        self.app
            .session
            .selection
            .select_clip(clip_id.to_owned(), Some(kind), false)
            .expect("tour clip selection must be valid");
    }

    fn select_light_theme(&mut self) {
        if !self
            .app
            .theme
            .user_themes
            .iter()
            .any(|theme| theme.id == LIGHT_THEME_ID)
        {
            self.app
                .theme
                .user_themes
                .push(crate::ui::theme::UserTheme {
                    id: LIGHT_THEME_ID.to_owned(),
                    name: "pale".to_owned(),
                    main: Rgb::from_u8(0xd8, 0xe4, 0xff),
                    overrides: [None, None, None, None, None],
                    clips: BTreeMap::new(),
                });
        }
        self.app.theme.select_user_theme(LIGHT_THEME_ID);
    }
}

fn collect_tour_text_positions(shape: &egui::epaint::Shape, wanted: &str, out: &mut Vec<Pos2>) {
    match shape {
        egui::epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_tour_text_positions(shape, wanted, out);
            }
        }
        egui::epaint::Shape::Text(text) if text.galley.job.text == wanted => {
            out.push(text.visual_bounding_rect().center());
        }
        _ => {}
    }
}

fn find_tour_text_tile(output: &egui::FullOutput) -> Option<Pos2> {
    let mut positions = Vec::new();
    for clipped in &output.shapes {
        collect_tour_text_positions(&clipped.shape, "Text", &mut positions);
    }
    positions
        .into_iter()
        .find(|pos| pos.x < 390.0 && pos.y > 40.0)
}

struct TourIds {
    scene_clip_id: String,
    camera_id: String,
    text3d_id: String,
    bloom_effect_id: String,
    text2d_clip_id: String,
    shape_plus_clip_id: String,
}

fn install_tour_project(app: &mut ZoidCraftApp) -> TourIds {
    let PracticalIntroScene {
        mut session,
        scene_clip_id,
        camera_id,
        text3d_id,
        bloom_effect_id,
        text2d_clip_id,
        shape_plus_clip_id,
        ..
    } = build_practical_intro_session();
    if session.document().audio_tracks.len() < 2 {
        session
            .execute(Command::AddAudioTrack {
                name: Some("A2 Music Bed".to_owned()),
            })
            .expect("add second audio track");
    }
    let sample_rate = 8_000u32;
    let sample_count = sample_rate as usize / 2;
    let samples = (0..sample_count)
        .map(|i| {
            let phase = i as f32 / sample_rate as f32 * 440.0 * std::f32::consts::TAU;
            let s = phase.sin() * 0.18;
            [s, s]
        })
        .collect::<Vec<_>>();
    let wav = zc_audio::encode_wav_pcm16_stereo(&samples, sample_rate);
    let audio_asset =
        session
            .project
            .insert_binary_asset(AssetKind::Av, "tour-tone.wav".to_owned(), wav);
    let audio_track = session.document().audio_tracks[0].id.clone();
    let audio_clip_id = session
        .execute(Command::AddClip {
            track_id: audio_track,
            kind: "audio".to_owned(),
            name: Some("Tour Tone".to_owned()),
            start: 12.0,
            length: 120.0,
        })
        .expect("add tour audio clip")["clip_id"]
        .as_str()
        .expect("audio clip id")
        .to_owned();
    session
        .execute(Command::SetPropertyValue {
            target_id: audio_clip_id,
            property: "assetId".to_owned(),
            value: json!(audio_asset),
        })
        .expect("bind tour audio asset");
    session
        .set_work_area(24.0, 132.0)
        .expect("narrow tour work area");
    session
        .execute(Command::SetFrame { frame: 45.0 })
        .expect("seek tour frame");
    session.playback.editing_camera = false;
    session.playback.transform_controls_2d = false;
    session
        .selection
        .select_clip(scene_clip_id.clone(), Some("scene"), false)
        .expect("select default scene clip");

    app.session = session;
    let fps = app.session.document().fps.max(1.0);
    let seq_len = app.session.document().sequence_length.max(1.0);
    app.audio_clock = MasterPlaybackClock::new(fps, seq_len);
    app.audio_clock.set_loop(app.session.playback.looping);
    app.last_audio_fps = fps;
    app.last_audio_seq_len = seq_len;
    app.last_audio_frame = app.session.playback.current_frame;
    app.force_single_render = true;
    sync_export_settings_from_session(&app.session, &mut app.workspace.panels.export_settings);
    TourIds {
        scene_clip_id,
        camera_id,
        text3d_id,
        bloom_effect_id,
        text2d_clip_id,
        shape_plus_clip_id,
    }
}

fn add_tour_mask(
    app: &mut ZoidCraftApp,
    shape_clip_id: &str,
) -> crate::ui::viewport::PathContourSource {
    let clip_uuid = Uuid::parse_str(shape_clip_id).expect("shape clip uuid");
    let path = zc_session::path_model::new_path(
        &[
            zc_session::path_model::PathVertex::corner([110.0, 84.0]),
            zc_session::path_model::PathVertex::corner([510.0, 84.0]),
            zc_session::path_model::PathVertex::corner([510.0, 285.0]),
            zc_session::path_model::PathVertex::corner([110.0, 285.0]),
        ],
        vec!["corner".to_owned(); 4],
        true,
    );
    let mut mask = zc_session::path_model::new_layer_mask(0, &path);
    mask.id = "ui-tour-mask".to_owned();
    app.session
        .execute(Command::AddLayerMask {
            clip_id: clip_uuid,
            mask,
        })
        .expect("add tour mask");
    crate::ui::viewport::PathContourSource::LayerMask {
        mask_id: "ui-tour-mask".to_owned(),
    }
}

fn populate_pen_draft(app: &mut ZoidCraftApp, clip_id: &str) {
    let vertex = |x, y| crate::ui::viewport::BezierVertex2D {
        point: [x, y],
        in_h: [x, y],
        out_h: [x, y],
    };
    app.viewport.active_draw_tool = Some(0);
    app.workspace.viewport_draw_tool = Some(0);
    app.viewport.pen_draft = Some(crate::ui::viewport::PenDraftState {
        clip_id: clip_id.to_owned(),
        is_shape_plus: true,
        vertices: vec![
            vertex(-150.0, 62.0),
            vertex(-38.0, -72.0),
            vertex(96.0, 42.0),
        ],
        vertex_modes: vec!["corner".to_owned(); 3],
        dragging_handle: false,
        alt_broke: false,
    });
}

#[test]
#[ignore = "requires a software GPU; run in the dedicated ui-tour CI job"]
fn ui_tour_captures_real_app_screenshots() -> Result<(), String> {
    let out_dir = tour_output_dir();
    if out_dir.exists() {
        fs::remove_dir_all(&out_dir)
            .map_err(|err| format!("clean {}: {err}", out_dir.display()))?;
    }
    fs::create_dir_all(&out_dir).map_err(|err| format!("create {}: {err}", out_dir.display()))?;

    let mut tour = UiTourHarness::new(TOUR_WIDTH, TOUR_HEIGHT, out_dir.clone())?;
    let ids = install_tour_project(&mut tour.app);

    // Exercise the input path before capturing: a harmless pointer click in the lower-right
    // corner and an Escape key tap both travel through the real app's raw-input/event handling.
    tour.click_at(pos2(TOUR_WIDTH as f32 - 4.0, TOUR_HEIGHT as f32 - 4.0))?;
    tour.tap_key(Key::Escape)?;
    tour.app.workspace.focused_panel = PanelFocus::None;

    tour.capture_both("01-default", 2)?;

    tour.open_tab(SideTab::Media);
    tour.capture_both("02-tab-media", 2)?;

    // Keep a real drag active while capturing: the payload ghost follows the pointer over the
    // timeline, and the timeline paints its drop preview/insertion affordance in the same frame.
    tour.resize(TOUR_WIDTH, TOUR_HEIGHT)?;
    let media_frame = tour.render_frame_with_output(Vec::new())?;
    let tile_pos = find_tour_text_tile(&media_frame)
        .ok_or_else(|| "Text tile was not visible for the media-drag tour shot".to_owned())?;
    let timeline_target = tour
        .app
        .timeline
        .last_video_lanes_rect
        .map(|rect| pos2(rect.center().x, rect.top() + 18.0))
        .ok_or_else(|| "timeline lanes were not visible for the media-drag tour shot".to_owned())?;
    tour.press_at(tile_pos)?;
    tour.drag_to(pos2(
        (tile_pos.x + timeline_target.x) * 0.5,
        (tile_pos.y + timeline_target.y) * 0.5,
    ))?;
    tour.drag_to(timeline_target)?;
    if egui::DragAndDrop::payload::<crate::ui::timeline::MediaDragPayload>(&tour.ctx).is_none() {
        return Err("the Text tile drag payload was not active for the tour shot".to_owned());
    }
    tour.capture_current("02b-media-drag-timeline-1280x748.png")?;
    tour.tap_key(Key::Escape)?;
    tour.release_at(timeline_target)?;

    tour.open_tab(SideTab::Sequence);
    tour.capture_both("03-tab-sequence", 2)?;

    tour.open_tab(SideTab::Edit);
    tour.select_clip(&ids.text2d_clip_id, "text");
    tour.capture_both("04-inspector-text-edit", 2)?;

    tour.open_tab(SideTab::Edit);
    tour.select_clip(&ids.shape_plus_clip_id, "zoidium:shape-plus/shape-layer");
    tour.capture_both("05-inspector-shape-edit", 2)?;

    tour.open_tab(SideTab::Objects);
    tour.select_clip(&ids.scene_clip_id, "scene");
    tour.app
        .session
        .selection
        .select_object_3d(ids.text3d_id.clone(), "Text3D", false)
        .expect("select 3D text object");
    tour.capture_both("06-inspector-3d-objects", 2)?;

    tour.open_tab(SideTab::Effects);
    tour.select_clip(&ids.scene_clip_id, "scene");
    tour.app.workspace.panels.add_effect_open = true;
    tour.app.workspace.panels.add_effect_picker.query = "bl".to_owned();
    tour.capture_both("07-effects-picker", 2)?;

    tour.app.workspace.panels.add_effect_open = false;
    tour.tap_key(Key::Escape)?;
    tour.open_tab(SideTab::Effects);
    tour.select_clip(&ids.scene_clip_id, "scene");
    tour.app
        .session
        .selection
        .select_effect(ids.bloom_effect_id.clone(), "bloom", false)
        .expect("select bloom effect");
    tour.capture_both("08-inspector-effect", 2)?;

    tour.open_tab(SideTab::Edit);
    tour.select_clip(&ids.shape_plus_clip_id, "zoidium:shape-plus/shape-layer");
    populate_pen_draft(&mut tour.app, &ids.shape_plus_clip_id);
    tour.capture_both("09-pen-tool-draft", 2)?;

    let mask_source = add_tour_mask(&mut tour.app, &ids.shape_plus_clip_id);
    tour.open_tab(SideTab::Edit);
    tour.select_clip(&ids.shape_plus_clip_id, "zoidium:shape-plus/shape-layer");
    tour.app.viewport.active_draw_tool = Some(1);
    tour.app.workspace.viewport_draw_tool = Some(1);
    tour.app.viewport.set_path_vertex_selection(
        ids.shape_plus_clip_id.clone(),
        mask_source,
        BTreeSet::from([1, 2]),
        Some(1),
    );
    tour.capture_both("10-mask-tool-selected", 2)?;
    tour.app
        .session
        .execute(Command::RemoveLayerMask {
            clip_id: Uuid::parse_str(&ids.shape_plus_clip_id).expect("shape clip uuid"),
            mask_id: "ui-tour-mask".to_owned(),
        })
        .expect("remove tour mask");
    tour.clear_transient_ui();

    tour.open_tab(SideTab::Objects);
    tour.select_clip(&ids.scene_clip_id, "scene");
    tour.app
        .session
        .selection
        .select_object_3d(ids.camera_id.clone(), "PerspectiveCamera", false)
        .expect("select camera object");
    tour.app.graph_editor.open = true;
    tour.app.workspace.graph_open = true;
    tour.app.graph_editor.focused_property = Some((ids.camera_id.clone(), "position".to_owned()));
    tour.app.graph_editor.follow_selection = false;
    tour.capture_both("11-graph-editor-keyframes", 16)?;

    tour.clear_transient_ui();
    tour.select_clip(&ids.scene_clip_id, "scene");
    tour.app.workspace.maximized_panel = Some(PanelFocus::Timeline);
    tour.capture_both("12-timeline-workarea", 2)?;
    tour.app.workspace.maximized_panel = None;

    tour.open_tab(SideTab::Export);
    tour.capture_both("13-tab-export", 2)?;

    tour.open_tab(SideTab::Restore);
    tour.capture_both("14-tab-restore", 2)?;

    tour.open_tab(SideTab::Plugins);
    tour.capture_both("15-tab-plugins", 2)?;

    tour.open_tab(SideTab::Assets);
    tour.capture_both("16-tab-assets", 2)?;

    tour.open_tab(SideTab::About);
    tour.capture_both("17-tab-about", 2)?;

    tour.open_tab(SideTab::Settings);
    tour.capture_both("18-tab-settings", 2)?;

    tour.open_tab(SideTab::Settings);
    tour.app.workspace.panels.theme_editor.open();
    tour.capture_both("19-theme-editor", 16)?;

    tour.select_light_theme();
    tour.clear_transient_ui();
    tour.app.workspace.open_tab(SideTab::Media);
    tour.select_clip(&ids.scene_clip_id, "scene");
    tour.capture_both("20-light-default", 2)?;

    tour.app.workspace.open_tab(SideTab::Edit);
    tour.select_clip(&ids.text2d_clip_id, "text");
    tour.capture_both("21-light-inspector-text", 2)?;

    tour.app.workspace.open_tab(SideTab::Effects);
    tour.select_clip(&ids.scene_clip_id, "scene");
    tour.app
        .session
        .selection
        .select_effect(ids.bloom_effect_id.clone(), "bloom", false)
        .expect("select bloom effect for light shot");
    tour.capture_both("22-light-inspector-effect", 2)?;

    tour.app.workspace.open_tab(SideTab::Objects);
    tour.select_clip(&ids.scene_clip_id, "scene");
    tour.app
        .session
        .selection
        .select_object_3d(ids.camera_id.clone(), "PerspectiveCamera", false)
        .expect("select camera object for light graph");
    tour.app.graph_editor.open = true;
    tour.app.workspace.graph_open = true;
    tour.capture_both("23-light-graph-editor", 16)?;

    tour.clear_transient_ui();
    tour.open_tab(SideTab::Objects);
    tour.select_clip(&ids.shape_plus_clip_id, "zoidium:shape-plus/shape-layer");
    tour.capture_both("24-shape-contents", 2)?;

    // The floating Color Looks editor uses the same shared rows for its tool chain. Keep
    // auto-apply off: this capture exercises layout and interaction only, not the bloom effect.
    tour.clear_transient_ui();
    tour.open_tab(SideTab::Effects);
    tour.select_clip(&ids.scene_clip_id, "scene");
    tour.app.workspace.panels.looks_editor.open_for_effect(
        ids.bloom_effect_id.clone(),
        "Color Looks",
        Some(&json!([
            {"toolId": "warm-cool", "enabled": true, "params": {"warmCool": 0.35, "exposure": 0.08}},
            {"toolId": "curves", "enabled": true, "params": {}},
            {"toolId": "vignette", "enabled": false, "params": {"amount": 0.25}}
        ])),
    );
    tour.app.workspace.panels.looks_editor.auto_apply = false;
    tour.capture_both("25-color-looks-rows", 8)?;

    let mut names = fs::read_dir(&out_dir)
        .map_err(|err| format!("read {}: {err}", out_dir.display()))?
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    names.sort();
    fs::write(out_dir.join("manifest.txt"), names.join("\n") + "\n")
        .map_err(|err| format!("write manifest: {err}"))?;
    assert_eq!(names.len(), 51, "expected 51 UI tour PNGs, got {names:?}");
    Ok(())
}
