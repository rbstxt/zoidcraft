//! The preview from edit to picture: worker, cache and presenter together on a real device.

use super::*;

const FRAMES: i64 = 24;

/// Runs a future that never really waits.
fn ready<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

fn render_state() -> Option<egui_wgpu::RenderState> {
    let instance = wgpu::Instance::default();
    let adapter = [false, true]
        .into_iter()
        .find_map(|force_fallback_adapter| {
            ready(instance.request_adapter(&wgpu::RequestAdapterOptions {
                force_fallback_adapter,
                ..Default::default()
            }))
            .ok()
        })?;
    let (device, queue) = ready(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    let target_format = wgpu::TextureFormat::Rgba8Unorm;
    let renderer = egui_wgpu::Renderer::new(&device, target_format, Default::default());
    Some(egui_wgpu::RenderState {
        adapter,
        available_adapters: Vec::new(),
        instance,
        device,
        queue,
        target_format,
        renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
    })
}

struct Preview {
    app: ZoidCraftApp,
    ctx: egui::Context,
    clip: String,
}

impl Preview {
    /// A small composition with a shape from frame 12 to 18 above the default scene.
    fn new() -> Option<Self> {
        let ctx = egui::Context::default();
        let mut app = make_headless_app_for_test();
        app.renderer = Some(ViewportGpuPresenter::from_eframe(render_state()?, &ctx));
        let mut run = |command| app.session.execute(command).expect("set up the project");
        run(Command::SetResolution {
            width: 96,
            height: 64,
        });
        run(Command::SetSequenceLength {
            frames: FRAMES as f64,
        });
        run(Command::AddVideoTrack { name: None });
        let track_id = app.session.document().video_tracks[1].id.clone();
        let clip = app
            .session
            .execute(Command::AddClip {
                track_id,
                kind: "shape".to_owned(),
                name: None,
                start: 12.0,
                length: 6.0,
            })
            .expect("add a clip")["clip_id"]
            .as_str()
            .expect("clip id")
            .to_owned();
        app.session.playback.editing_camera = false;
        Some(Self { app, ctx, clip })
    }

    /// One UI pass, with the user away from the keyboard or not.
    fn pass(&mut self, idle: bool) -> Vec<(f64, f64)> {
        self.app.last_input_at = if idle { -10.0 } else { 0.0 };
        self.app.update_viewport_gpu(&self.ctx);
        self.spans()
    }

    fn spans(&mut self) -> Vec<(f64, f64)> {
        let renderer = self.app.renderer.as_mut().expect("renderer");
        renderer.preview_cache_spans().to_vec()
    }

    /// Runs UI passes until `done`.
    fn run(&mut self, idle: bool, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.pass(idle);
            assert_eq!(self.app.last_viewport_render_error, None);
            if done(self) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{what}: cached {:?}, showing {:?}",
                self.spans(),
                self.shown_frame()
            );
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn shown_frame(&self) -> Option<i64> {
        self.app.renderer.as_ref()?.shown_frame()
    }

    fn execute(&mut self, command: Command) {
        self.app.session.execute(command).expect("command");
    }
}

fn whole() -> Vec<(f64, f64)> {
    vec![(0.0, FRAMES as f64)]
}

#[test]
fn idle_fill_caches_everything_and_an_edit_drops_only_the_frames_it_touches() {
    let Some(mut preview) = Preview::new() else {
        return;
    };
    // Playback left holes behind; once the user is idle every one of them is filled.
    preview.execute(Command::SetFrame { frame: 20.0 });
    preview.run(true, "fill", |preview| preview.spans() == whole());
    assert_eq!(preview.shown_frame(), Some(20));

    let clip = preview.clip.clone();
    preview.execute(Command::SetPropertyValue {
        target_id: clip.clone(),
        property: "opacity".to_owned(),
        value: json!(0.5),
    });
    assert_eq!(
        preview.pass(false),
        [(0.0, 12.0), (18.0, FRAMES as f64)],
        "only the clip's own frames are gone"
    );
    preview.execute(Command::Undo);
    assert_eq!(preview.pass(false), whole(), "undo finds them again");
    preview.execute(Command::Redo);
    preview.run(true, "refill", |preview| preview.spans() == whole());

    // What cannot be seen costs nothing.
    let _ = preview
        .app
        .session
        .selection
        .select_clip(clip, Some("shape"), false);
    let audio_track = preview.app.session.document().audio_tracks[0].id.clone();
    preview.execute(Command::SetTrackEnabled {
        track_id: audio_track,
        enabled: false,
    });
    assert_eq!(preview.pass(false), whole());
}

#[test]
fn scrubbing_ends_on_the_newest_frame_and_input_holds_back_the_fill() {
    let Some(mut preview) = Preview::new() else {
        return;
    };
    for frame in 0..FRAMES {
        preview.execute(Command::SetFrame {
            frame: frame as f64,
        });
        preview.pass(false);
    }
    preview.run(false, "scrub", |preview| {
        preview.shown_frame() == Some(FRAMES - 1)
    });
    // Requests that were overtaken before they started are never rendered.
    let rendered = preview.spans();
    for _ in 0..50 {
        preview.pass(false);
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(preview.spans(), rendered, "nothing renders during input");
}

#[test]
fn render_time_report_tracks_the_playhead_frame() {
    let Some(mut preview) = Preview::new() else {
        return;
    };
    preview.app.timeline.render_times_visible = true;
    preview.execute(Command::SetFrame { frame: 0.0 });
    preview.run(false, "measure first frame", |preview| {
        preview.shown_frame() == Some(0) && preview.app.timeline.render_time_report.is_some()
    });
    assert!(
        preview
            .app
            .timeline
            .render_time_report
            .as_ref()
            .is_some_and(|report| !report.clips.is_empty())
    );

    preview.execute(Command::SetFrame { frame: 1.0 });
    preview.pass(false);
    assert!(
        preview.app.timeline.render_time_report.is_none(),
        "the previous frame's cost must not be shown under a moved playhead"
    );
    preview.run(false, "measure second frame", |preview| {
        preview.shown_frame() == Some(1) && preview.app.timeline.render_time_report.is_some()
    });
}

#[test]
fn cached_frames_are_measured_once_when_render_times_open() {
    let Some(mut preview) = Preview::new() else {
        return;
    };
    preview.execute(Command::SetFrame { frame: 0.0 });
    preview.run(true, "fill cache", |preview| preview.spans() == whole());
    assert!(preview.app.timeline.render_time_report.is_none());

    preview.app.timeline.render_times_visible = true;
    preview.run(false, "measure cached frame", |preview| {
        preview.app.timeline.render_time_report.is_some()
    });
    let serial = preview
        .app
        .renderer
        .as_ref()
        .expect("renderer")
        .render_request_serial();
    for _ in 0..12 {
        preview.pass(false);
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        preview
            .app
            .renderer
            .as_ref()
            .expect("renderer")
            .render_request_serial(),
        serial,
        "a cached frame must be profiled once, not on every UI pass"
    );

    preview.execute(Command::SetFrame { frame: 5.0 });
    preview.pass(false);
    assert!(
        preview.app.timeline.render_time_report.is_none(),
        "another cached frame must show a dash until it is measured"
    );
    preview.run(false, "measure second cached frame", |preview| {
        preview.shown_frame() == Some(5) && preview.app.timeline.render_time_report.is_some()
    });
}

#[test]
fn playback_never_shows_a_frame_before_its_time_and_leaves_no_holes() {
    let Some(mut preview) = Preview::new() else {
        return;
    };
    preview.run(false, "first frame", |preview| {
        preview.shown_frame() == Some(0)
    });
    preview.execute(Command::SetSpeed { speed: 1.0 });
    // Two seconds of time for less than one second of frames, in steps that skip frames.
    for step in 0..60 {
        let frame = (step * 5 / 2) % FRAMES;
        preview.app.session.playback.current_frame = frame as f64;
        preview.pass(false);
        let shown = preview.shown_frame().expect("a picture");
        assert!(
            shown <= frame || step * 5 / 2 >= FRAMES,
            "{shown} at {frame}"
        );
        thread::sleep(Duration::from_millis(5));
    }
    preview.execute(Command::SetFrame { frame: 3.0 });
    preview.run(true, "holes", |preview| preview.spans() == whole());
    assert_eq!(preview.shown_frame(), Some(3));
}

#[test]
fn the_eyedropper_reads_the_picture_without_blocking() {
    let Some(mut preview) = Preview::new() else {
        return;
    };
    let scene = preview.app.session.document().video_tracks[0].clips[0]
        .id
        .clone();
    preview.execute(Command::DeleteClip { clip_id: scene });
    preview.execute(Command::SetPropertyValue {
        target_id: "sequence".to_owned(),
        property: "backgroundColor".to_owned(),
        value: json!([1.0, 0.0, 0.0]),
    });
    preview.run(false, "picture", |preview| preview.shown_frame().is_some());

    let clip = preview.clip.clone();
    let revision = preview.app.session.revision();
    preview
        .app
        .sample_viewport_color((clip, "color".to_owned()), 0.5, 0.5);
    preview.run(false, "sample", |preview| {
        preview.app.poll_viewport_color();
        preview.app.pending_color_sample.is_none()
    });
    assert_ne!(preview.app.session.revision(), revision, "one undo step");
    let color = preview
        .app
        .session
        .document()
        .video_tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|clip| clip.id == preview.clip)
        .and_then(|clip| clip.properties.get("color"))
        .map(|property| property.default_value.clone())
        .expect("sampled color");
    assert!(color[0].as_f64().unwrap_or_default() > 0.9, "{color}");
    assert!(color[1].as_f64().unwrap_or(1.0) < 0.1, "{color}");
}

/// Tiny deterministic random stream, so a failure can be repeated.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn readback_shown(preview: &Preview) -> Vec<u8> {
    let renderer = preview.app.renderer.as_ref().expect("renderer");
    let target = renderer.shown_target().expect("a shown picture");
    let mut out = Vec::new();
    zc_render::readback_rgba8(&renderer.gpu, &target, &mut out).expect("readback");
    out
}

#[test]
fn random_edits_never_serve_a_stale_pixel() {
    let Some(mut preview) = Preview::new() else {
        return;
    };
    // Flat shapes only: 3D shading is allowed to be noisy, the cache test is not.
    let scene = preview.app.session.document().video_tracks[0].clips[0]
        .id
        .clone();
    preview.execute(Command::DeleteClip { clip_id: scene });

    let clip = preview.clip.clone();
    let track = preview.app.session.document().video_tracks[1].id.clone();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..48 {
        let opacity = 0.2 + rng.below(80) as f64 / 100.0;
        let red = rng.below(100) as f64 / 100.0;
        let green = rng.below(100) as f64 / 100.0;
        let blue = rng.below(100) as f64 / 100.0;
        let command = match rng.below(10) {
            0 => Command::SetPropertyValue {
                target_id: clip.clone(),
                property: "opacity".to_owned(),
                value: json!(opacity),
            },
            1 => Command::SetPropertyValue {
                target_id: clip.clone(),
                property: "color".to_owned(),
                value: json!([red, green, blue]),
            },
            2 => Command::MoveClip {
                clip_id: clip.clone(),
                target_track_id: None,
                start: rng.below(16) as f64,
            },
            3 => Command::TrimClipRight {
                clip_id: clip.clone(),
                delta_frames: rng.below(7) as f64 - 3.0,
                rate_stretch: false,
            },
            4 => Command::TrimClipLeft {
                clip_id: clip.clone(),
                delta_frames: rng.below(7) as f64 - 3.0,
                rate_stretch: false,
            },
            5 => Command::Undo,
            6 => Command::Redo,
            7 => Command::SetTrackEnabled {
                track_id: track.clone(),
                enabled: rng.below(2) == 0,
            },
            8 => Command::SplitClip {
                clip_id: clip.clone(),
                at_frame: 2.0 + rng.below(20) as f64,
            },
            _ => Command::DuplicateClip {
                clip_id: clip.clone(),
            },
        };
        // Random operations can be impossible after earlier ones; that is fine.
        let _ = preview.app.session.execute(command);
        preview.execute(Command::SetFrame {
            frame: rng.below(FRAMES as u64) as f64,
        });
        preview.pass(rng.below(2) == 0);
    }

    // Whatever the edits left behind, the cache fills again and then every frame it
    // serves must be exactly what a fresh render of that frame produces. Random undo
    // can reach back into the setup, so the stage is set again first.
    preview.execute(Command::SetResolution {
        width: 96,
        height: 64,
    });
    preview.execute(Command::SetSequenceLength {
        frames: FRAMES as f64,
    });
    if preview.app.session.document().video_tracks.len() < 2 {
        preview.execute(Command::AddVideoTrack { name: None });
    }
    if !preview
        .app
        .session
        .document()
        .video_tracks
        .iter()
        .flat_map(|track| &track.clips)
        .any(|entry| entry.id == clip)
    {
        let track_id = preview.app.session.document().video_tracks[1].id.clone();
        let _ = preview.app.session.execute(Command::AddClip {
            track_id,
            kind: "shape".to_owned(),
            name: None,
            start: 12.0,
            length: 6.0,
        });
    }
    loop {
        let id = preview.app.session.document().video_tracks[0]
            .clips
            .first()
            .map(|clip| clip.id.clone());
        let Some(id) = id else { break };
        let _ = preview
            .app
            .session
            .execute(Command::DeleteClip { clip_id: id });
    }
    for index in 1..preview.app.session.document().video_tracks.len() {
        let track_id = preview.app.session.document().video_tracks[index]
            .id
            .clone();
        let _ = preview.app.session.execute(Command::SetTrackEnabled {
            track_id,
            enabled: true,
        });
    }
    preview.run(true, "fill", |preview| preview.spans() == whole());
    for frame in [0, 5, 11, 13, 17, 23] {
        preview.execute(Command::SetFrame {
            frame: frame as f64,
        });
        preview.run(true, "seek", |preview| preview.shown_frame() == Some(frame));
        let cached = readback_shown(&preview);

        preview.app.force_single_render = true;
        preview.pass(false);
        preview.run(false, "fresh", |preview| {
            preview
                .app
                .renderer
                .as_ref()
                .is_some_and(|renderer| renderer.is_frame_cached(frame as f64))
        });
        preview.run(true, "reshow", |preview| {
            preview.shown_frame() == Some(frame)
        });
        let fresh = readback_shown(&preview);
        assert_eq!(
            cached, fresh,
            "frame {frame}: the cache served a different picture than a fresh render"
        );
    }
}
