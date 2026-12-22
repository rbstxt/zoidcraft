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
