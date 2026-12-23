//! Shows preview frames in the viewport and decides what the preview worker renders next.
//!
//! Nothing here waits for a render. Every pass picks the best finished picture for the playhead
//! and replaces the worker's plan: first the frame the user is looking at, then what playback
//! needs next, and while the app is idle the frames still missing around the playhead.

use super::*;
use crate::preview_cache::{Focus, PREFETCH_FRAMES, PreviewCache};
use crate::preview_worker::{Job, LiveProject, Outcome, PreviewWorker, RenderJob, Rendered};
use std::collections::VecDeque;
use zc_render::cache::mix_key;
use zc_render::{FrameFingerprint, GpuContext, RenderTimeReport};

/// Background frames planned at once; the plan is renewed long before they are done.
const PLANNED_FRAMES: usize = 6;
/// Finished frames kept at hand even when the cache has no room for them.
const RECENT_FRAMES: usize = 4;
/// How far playback looks back for a finished frame when the wanted one is missing.
const MAX_LATE_FRAMES: i64 = 120;
/// Seconds without input before missing frames are filled in.
const IDLE_SECONDS: f64 = 0.3;

const VIEW_PROJECT: u64 = 0;

/// Everything that decides which pictures the viewport shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PreviewTarget {
    pub(crate) revision: u64,
    pub(crate) composition: Option<Uuid>,
    pub(crate) focus: Focus,
    /// Composition length in frames.
    pub(crate) length: i64,
    /// Size of the pictures the cache bar stands for.
    pub(crate) size: [u32; 2],
    /// Size rendered during playback, smaller when adaptive quality has to keep up.
    pub(crate) playback_size: [u32; 2],
    /// Identifies a camera other than the project's own; [`VIEW_PROJECT`] otherwise.
    pub(crate) view: u64,
    /// Timeline frames that pass per second of playback.
    pub(crate) rate: f64,
}

pub(crate) struct PreviewOptions {
    /// Render the current frame again even if it is cached or drawing is paused.
    pub(crate) forced: bool,
    pub(crate) drawing_paused: bool,
    /// Nothing else needs the machine, so missing frames may be filled in.
    pub(crate) idle: bool,
    pub(crate) sharp_upscale: bool,
    pub(crate) cache_mib: u32,
    /// Measure per-track and per-clip render costs for newly rendered frames.
    pub(crate) profile_render_times: bool,
}

/// The property that asked for a color, and the color once it is read.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type PendingColorSample = ((String, String), Receiver<Result<Option<[f64; 3]>, String>>);

struct Shown {
    key: u64,
    frame: i64,
    serial: u64,
    target: Arc<RenderTarget>,
}

/// Typical time to render a frame at the current size.
#[derive(Default)]
struct RenderPace {
    size: [u32; 2],
    millis: f32,
    samples: u32,
}

impl RenderPace {
    fn record(&mut self, size: [u32; 2], millis: f32) {
        if self.size != size {
            *self = Self {
                size,
                ..Self::default()
            };
        }
        // The first frames also build pipelines and decode media, so forget them quickly.
        let weight = (1.0 / (self.samples + 1) as f32).max(0.2);
        self.millis += (millis - self.millis) * weight;
        self.samples += 1;
    }
}

pub(crate) struct ViewportGpuPresenter {
    pub(crate) gpu: GpuContext,
    render_state: egui_wgpu::RenderState,
    worker: PreviewWorker,
    texture_id: Option<egui::TextureId>,
    shown: Option<Shown>,
    sharp_upscale: bool,
    cache: PreviewCache<Arc<RenderTarget>>,
    cache_mib: u32,
    recent: VecDeque<(u64, Arc<RenderTarget>)>,
    target: Option<PreviewTarget>,
    fingerprint: FrameFingerprint,
    /// Revision and composition of `fingerprint`; `None` once the project changed unnoticed.
    fingerprint_of: Option<(u64, Option<Uuid>)>,
    /// Snapshot the worker renders from, taken when it is first needed after an edit.
    live: Option<Arc<LiveProject>>,
    /// Frames that cannot be rendered, until the next edit.
    failed: HashMap<u64, String>,
    forced: bool,
    serial: u64,
    requested_key: u64,
    /// Requests before this one belong to another composition.
    oldest_serial: u64,
    pace: RenderPace,
    latest_render_times: Option<(u64, Arc<RenderTimeReport>)>,
    profile_remeasure_key: Option<u64>,
    worker_profiling_enabled: bool,
}

impl ViewportGpuPresenter {
    /// Creates a presenter that shares `eframe`'s `wgpu::Device` and `wgpu::Queue`.
    pub(crate) fn from_eframe(render_state: egui_wgpu::RenderState, ctx: &egui::Context) -> Self {
        let gpu = GpuContext::from_shared(
            Arc::new(render_state.device.clone()),
            Arc::new(render_state.queue.clone()),
        );
        Self {
            worker: PreviewWorker::new(gpu.clone(), ctx.clone()),
            gpu,
            render_state,
            texture_id: None,
            shown: None,
            sharp_upscale: false,
            cache: PreviewCache::new(0, cfg!(not(target_arch = "wasm32"))),
            cache_mib: 0,
            recent: VecDeque::with_capacity(RECENT_FRAMES),
            target: None,
            fingerprint: FrameFingerprint::default(),
            fingerprint_of: None,
            live: None,
            failed: HashMap::new(),
            forced: false,
            serial: 0,
            requested_key: 0,
            oldest_serial: 0,
            pace: RenderPace::default(),
            latest_render_times: None,
            profile_remeasure_key: None,
            worker_profiling_enabled: false,
        }
    }

    pub(crate) fn texture_id(&self) -> Option<egui::TextureId> {
        self.shown.as_ref().and(self.texture_id)
    }

    pub(crate) fn shown_target(&self) -> Option<Arc<RenderTarget>> {
        self.shown.as_ref().map(|shown| Arc::clone(&shown.target))
    }

    #[cfg(test)]
    pub(crate) fn shown_frame(&self) -> Option<i64> {
        self.shown.as_ref().map(|shown| shown.frame)
    }

    /// Whether the viewport shows exactly the picture last asked for.
    #[cfg(test)]
    pub(crate) fn is_up_to_date(&self) -> bool {
        self.target.is_some_and(|target| {
            let wanted = self.key(target.focus.frame, target.size);
            self.shown.as_ref().is_some_and(|shown| shown.key == wanted)
        })
    }

    pub(crate) fn preview_cache_used_bytes(&self) -> u64 {
        self.cache.used_bytes() as u64
    }

    pub(crate) fn preview_cache_spans(&mut self) -> &[(f64, f64)] {
        self.cache.spans()
    }

    /// Report for the shown playhead frame. During playback the most recent paused measurement
    /// intentionally stays visible because playback frames themselves are not profiled.
    pub(crate) fn render_time_report_for(
        &self,
        target: &PreviewTarget,
    ) -> Option<Arc<RenderTimeReport>> {
        let (key, report) = self.latest_render_times.as_ref()?;
        if target.focus.direction != 0 || *key == self.key(target.focus.frame, target.size) {
            Some(Arc::clone(report))
        } else {
            None
        }
    }

    /// Counts user-visible render requests, so tests can prove a cached frame is measured once.
    #[cfg(test)]
    pub(crate) fn render_request_serial(&self) -> u64 {
        self.serial
    }

    /// Whether playback can show `frame` without rendering it, at either the paused or the
    /// adaptive playback resolution of the current view.
    pub(crate) fn is_frame_cached(&self, frame: f64) -> bool {
        let Some(target) = self.target else {
            return false;
        };
        let frame = frame.round() as i64;
        [target.size, target.playback_size].into_iter().any(|size| {
            let key = self.key(frame, size);
            self.cache.contains(key) || self.recent.iter().any(|(recent, _)| *recent == key)
        })
    }

    pub(crate) fn target(&self) -> Option<PreviewTarget> {
        self.target
    }

    /// Typical render time in milliseconds at `size`, once it is known.
    pub(crate) fn render_millis(&self, size: [u32; 2]) -> Option<f32> {
        (self.pace.size == size && self.pace.samples >= 4).then_some(self.pace.millis)
    }

    /// Drops all pictures and loaded media, for another project or when media tools changed.
    pub(crate) fn invalidate(&mut self) {
        self.worker.reset();
        self.cache.clear();
        self.recent.clear();
        self.failed.clear();
        self.shown = None;
        self.project_changed();
    }

    /// Looks at the project again although its revision did not change.
    pub(crate) fn project_changed(&mut self) {
        self.fingerprint_of = None;
    }

    /// Runs `task` with the preview's render engine, before any further preview frame.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn run(&self, task: impl FnOnce(&mut ProjectRenderEngine) + Send + 'static) {
        self.worker.run(task);
    }

    /// Updates the viewport picture and the render plan. Returns whether the frame under the
    /// playhead could be rendered, or `None` while it is still on its way.
    pub(crate) fn update(
        &mut self,
        session: &Session,
        viewport: &ViewportState,
        target: PreviewTarget,
        options: &PreviewOptions,
    ) -> Option<Result<(), String>> {
        if self.sharp_upscale != options.sharp_upscale {
            self.sharp_upscale = options.sharp_upscale;
            self.bind_shown();
        }
        self.sync(session, target);
        if self.cache_mib != options.cache_mib {
            self.cache_mib = options.cache_mib;
            let budget = (options.cache_mib as usize).saturating_mul(1024 * 1024);
            self.cache.set_budget(budget, &target.focus);
        }
        self.receive(&target);

        let wanted = self.key(target.focus.frame, target.size);
        if options.forced {
            self.forced = true;
            self.cache.discard(wanted);
            self.recent.retain(|(key, _)| *key != wanted);
            self.failed.remove(&wanted);
            if let Some(shown) = &mut self.shown {
                shown.key = 0;
            }
        }
        if options.drawing_paused && !self.forced {
            self.worker.set_plan([]);
            return None;
        }
        self.present(&target);
        let plan = self.plan(session, viewport, &target, options);
        self.worker.set_plan(plan);
        #[cfg(target_arch = "wasm32")]
        if self.worker.run_next() {
            self.receive(&target);
            self.present(&target);
        }

        if self.shown.as_ref().is_some_and(|shown| shown.key == wanted) {
            self.forced = false;
            return Some(Ok(()));
        }
        let error = self.failed.get(&wanted)?.clone();
        self.forced = false;
        Some(Err(error))
    }

    /// Content key of a timeline frame rendered at `size` in the current view.
    fn key(&self, frame: i64, size: [u32; 2]) -> u64 {
        let view = self.target.map_or(VIEW_PROJECT, |target| target.view);
        mix_key(
            self.fingerprint.frame_key(frame as f64),
            &[u64::from(size[0]) << 32 | u64::from(size[1]), view],
        )
    }

    /// Finds out which cached frames are still right after an edit or a change of view.
    fn sync(&mut self, session: &Session, target: PreviewTarget) {
        let before = self.target.replace(target);
        let mut changed = before.is_none_or(|before| {
            (before.size, before.view, before.length) != (target.size, target.view, target.length)
        });
        if before.is_none_or(|before| before.composition != target.composition) {
            self.shown = None;
            self.oldest_serial = self.serial + 1;
            self.requested_key = 0;
            self.live = None;
            self.latest_render_times = None;
            self.profile_remeasure_key = None;
        }
        let identity = Some((target.revision, target.composition));
        if self.fingerprint_of != identity {
            let fingerprint =
                FrameFingerprint::new(&session.project, target.composition, &session.plugins);
            if fingerprint != self.fingerprint {
                self.fingerprint = fingerprint;
                self.live = None;
                self.latest_render_times = None;
                self.profile_remeasure_key = None;
                changed = true;
            }
            self.fingerprint_of = identity;
        }
        if changed {
            self.failed.clear();
            let mut cache = std::mem::replace(&mut self.cache, PreviewCache::new(0, false));
            cache.retarget(target.length, |frame| self.key(frame, target.size));
            self.cache = cache;
        }
    }

    /// Files away what the worker finished.
    fn receive(&mut self, target: &PreviewTarget) {
        let playing = target.focus.direction != 0;
        let mut newest: Option<Rendered> = None;
        for outcome in self.worker.take_outcomes() {
            match outcome {
                Outcome::Frame(rendered) => {
                    let size = [rendered.target.width, rendered.target.height];
                    if let Some(millis) = rendered.render_ms {
                        self.pace.record(size, millis);
                    }
                    if let Some(times) = &rendered.render_times
                        && rendered.key == self.key(target.focus.frame, target.size)
                    {
                        self.latest_render_times = Some((rendered.key, Arc::clone(times)));
                    }
                    if !rendered.provisional {
                        let bytes = size[0] as usize * size[1] as usize * 4;
                        let valid = rendered.key == self.key(rendered.frame, target.size);
                        self.cache.insert(
                            rendered.key,
                            rendered.frame,
                            valid,
                            Arc::clone(&rendered.target),
                            bytes,
                            &target.focus,
                        );
                        if self.recent.len() == RECENT_FRAMES {
                            self.recent.pop_front();
                        }
                        self.recent
                            .push_back((rendered.key, Arc::clone(&rendered.target)));
                    }
                    let wanted = if playing {
                        // Finished frames wait for their time; a stand-in is for right now.
                        rendered.provisional && rendered.frame == target.focus.frame
                    } else {
                        rendered.serial >= self.oldest_serial.max(1)
                    };
                    if wanted
                        && newest
                            .as_ref()
                            .is_none_or(|newest| newest.serial <= rendered.serial)
                    {
                        newest = Some(rendered);
                    }
                }
                Outcome::Failed { key, error } => {
                    // A frame that got lost on its way to or from main memory is rendered again.
                    if !self.cache.discard(key) {
                        self.failed.insert(key, error);
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                Outcome::Packed { key, packed } => {
                    self.cache.set_packed(key, packed, &target.focus);
                }
            }
        }
        // While scrubbing, a frame that comes in late is still better than an older one.
        if let Some(rendered) = newest
            && (playing
                || self
                    .shown
                    .as_ref()
                    .is_none_or(|shown| shown.serial < rendered.serial))
        {
            // The browser asks for another frame once its decoder has the picture. A native
            // stand-in never counts as the wanted frame, so it is rendered again.
            let settled = !rendered.provisional || cfg!(target_arch = "wasm32");
            self.show(Shown {
                key: if settled { rendered.key } else { 0 },
                frame: rendered.frame,
                serial: rendered.serial,
                target: rendered.target,
            });
        }
    }

    fn finished(&mut self, key: u64) -> Option<Arc<RenderTarget>> {
        self.cache.texture(key).cloned().or_else(|| {
            self.recent
                .iter()
                .find(|(recent, _)| *recent == key)
                .map(|(_, target)| Arc::clone(target))
        })
    }

    /// Shows the finished picture that suits the playhead best.
    fn present(&mut self, target: &PreviewTarget) {
        let focus = target.focus;
        // Playback drops frames instead of slowing down: a missing frame is replaced by the last
        // one that is ready, never by one that is still to come.
        let sizes = [target.size, target.playback_size];
        let (reach, sizes) = if focus.direction == 0 {
            (0, &sizes[..1])
        } else {
            (MAX_LATE_FRAMES, &sizes[..])
        };
        for late in 0..=reach {
            let frame = focus.frame - late * focus.direction;
            if late > 0 && !(focus.start..focus.end).contains(&frame) {
                return;
            }
            for &size in sizes {
                let key = self.key(frame, size);
                if self.shown.as_ref().is_some_and(|shown| shown.key == key) {
                    return;
                }
                if let Some(picture) = self.finished(key) {
                    self.show(Shown {
                        key,
                        frame,
                        serial: self.serial,
                        target: picture,
                    });
                    return;
                }
            }
            if late > 0
                && self
                    .shown
                    .as_ref()
                    .is_some_and(|shown| shown.frame == frame)
            {
                return;
            }
        }
    }

    fn show(&mut self, shown: Shown) {
        self.shown = Some(shown);
        self.bind_shown();
    }

    fn bind_shown(&mut self) {
        let Some(shown) = &self.shown else {
            return;
        };
        let filter = if self.sharp_upscale {
            wgpu::FilterMode::Nearest
        } else {
            wgpu::FilterMode::Linear
        };
        // `egui-wgpu` expects a non-sRGB view and converts from gamma itself.
        let device = &self.render_state.device;
        let view = &shown.target.view;
        let mut renderer = self.render_state.renderer.write();
        match self.texture_id {
            Some(id) => renderer.update_egui_texture_from_wgpu_texture(device, view, filter, id),
            None => self.texture_id = Some(renderer.register_native_texture(device, view, filter)),
        }
    }

    /// Whether playback or the background fill has nothing left to do for `frame`.
    fn is_settled(&self, frame: i64, size: [u32; 2], target: &PreviewTarget) -> bool {
        if self.cache.has_frame(frame) {
            return true;
        }
        let key = self.key(frame, size);
        self.failed.contains_key(&key)
            || (size != target.size && self.cache.contains(key))
            || self.recent.iter().any(|(recent, _)| *recent == key)
    }

    /// Lists what to do next, most urgent first.
    fn plan(
        &mut self,
        session: &Session,
        viewport: &ViewportState,
        target: &PreviewTarget,
        options: &PreviewOptions,
    ) -> Vec<Job> {
        let focus = target.focus;
        let playing = focus.direction != 0 && !options.drawing_paused;
        let mut plan = Vec::new();
        let mut renders: Vec<(i64, [u32; 2], u64)> = Vec::new();
        if !options.profile_render_times {
            self.latest_render_times = None;
            self.profile_remeasure_key = None;
        }

        let wanted = self.key(focus.frame, target.size);
        let is_shown = self.shown.as_ref().is_some_and(|shown| shown.key == wanted);
        if options.profile_render_times
            && !playing
            && is_shown
            && !self.failed.contains_key(&wanted)
            && self
                .latest_render_times
                .as_ref()
                .is_none_or(|(key, _)| *key != wanted)
        {
            // Planned again on every pass until the costs arrive, because a new plan replaces
            // everything that has not started; the worker ignores a job it already runs.
            if self.profile_remeasure_key != Some(wanted) {
                self.profile_remeasure_key = Some(wanted);
                self.requested_key = wanted;
                self.serial += 1;
            }
            renders.push((focus.frame, target.size, self.serial));
        } else if !playing && !is_shown && !self.failed.contains_key(&wanted) {
            if let Some(job) = self.unpack_job(focus.frame, target) {
                plan.push(job);
            } else {
                if self.requested_key != wanted || self.forced {
                    self.requested_key = wanted;
                    self.serial += 1;
                }
                renders.push((focus.frame, target.size, self.serial));
            }
        }

        if playing || (options.idle && !options.drawing_paused) {
            for frame in focus.frames(0, PREFETCH_FRAMES as usize, |_| true) {
                plan.extend(self.unpack_job(frame, target));
            }
        }
        if playing {
            let size = target.playback_size;
            // The browser renders right here, so the frame it starts now is shown now.
            let lead = if cfg!(target_arch = "wasm32") {
                0
            } else {
                let seconds = f64::from(self.pace.millis) / 1000.0;
                ((seconds * target.rate).ceil() as i64).clamp(1, focus.end - focus.start)
            };
            let soon = (lead + PREFETCH_FRAMES).unsigned_abs();
            let bytes = size[0] as usize * size[1] as usize * 4;
            let ahead = focus.frames(lead, PLANNED_FRAMES, |frame| {
                !self.is_settled(frame, size, target)
            });
            renders.extend(
                ahead
                    .into_iter()
                    .filter(|&frame| {
                        focus.rank(frame) <= soon
                            || (size == target.size && self.cache.has_room(frame, bytes, &focus))
                    })
                    .map(|frame| (frame, size, 0)),
            );
        } else if options.idle && !options.drawing_paused {
            let bytes = target.size[0] as usize * target.size[1] as usize * 4;
            let missing = focus.frames(0, PLANNED_FRAMES, |frame| {
                frame != focus.frame && !self.is_settled(frame, target.size, target)
            });
            renders.extend(
                missing
                    .into_iter()
                    .take_while(|&frame| self.cache.has_room(frame, bytes, &focus))
                    .map(|frame| (frame, target.size, 0)),
            );
        }

        // The snapshot is only taken when a render can start, however fast the edits come.
        if !renders.is_empty() && self.live.is_none() && !self.worker.is_busy() {
            let mut project = session.project.clone();
            let composition = target.composition.map(|id| id.to_string());
            promote_active_composition_for_export(&mut project, composition.as_deref());
            self.live = Some(Arc::new(LiveProject {
                project,
                plugins: session.plugins.clone(),
            }));
        }
        let live = self.live.clone();
        let mut renders = renders.into_iter().filter_map(|(frame, size, serial)| {
            Some(Job::Render(Box::new(RenderJob {
                key: self.key(frame, size),
                frame,
                width: size[0],
                height: size[1],
                live: Arc::clone(live.as_ref()?),
                overrides: render_overrides(session, viewport, target.view, frame, size),
                serial,
                profile_times: options.profile_render_times && serial != 0,
            })))
        });
        plan.extend(renders.next());
        #[cfg(not(target_arch = "wasm32"))]
        if (playing || options.idle)
            && let Some((key, picture)) = self.cache.next_to_pack(&focus)
        {
            plan.push(Job::Pack {
                key,
                target: Arc::clone(picture),
            });
        }
        plan.extend(renders);
        plan
    }

    /// Job that brings `frame` back to the GPU, if it is cached in main memory only.
    fn unpack_job(&self, frame: i64, target: &PreviewTarget) -> Option<Job> {
        let key = self.key(frame, target.size);
        let packed = self.cache.packed_only(key)?;
        Some(Job::Unpack {
            key,
            frame,
            width: target.size[0],
            height: target.size[1],
            packed,
        })
    }
}

impl Drop for ViewportGpuPresenter {
    fn drop(&mut self) {
        if let Some(id) = self.texture_id.take() {
            self.render_state.renderer.write().free_texture(&id);
        }
    }
}

/// Color under a normalized position of a picture, without its premultiplied alpha.
fn read_pixel(target: &RenderTarget, rgba: &[u8], norm_x: f32, norm_y: f32) -> Option<[f64; 3]> {
    let at = |norm: f32, size: u32| (norm.clamp(0.0, 1.0) * (size.max(1) - 1) as f32).round();
    let index = at(norm_y, target.height) as usize * target.width as usize
        + at(norm_x, target.width) as usize;
    let pixel = rgba.get(index * 4..index * 4 + 4)?;
    let alpha = f64::from(pixel[3]) / 255.0;
    let scale = if alpha > 1e-4 { 1.0 / alpha } else { 1.0 };
    let channel = |value: u8| (f64::from(value) / 255.0 * scale).clamp(0.0, 1.0);
    Some([channel(pixel[0]), channel(pixel[1]), channel(pixel[2])])
}

/// Identifies the camera the viewport looks through, with the selection the Editing Camera marks.
fn preview_view(session: &Session, viewport: &ViewportState) -> u64 {
    let Some(clip) = selected_single_scene3d_clip_uuid(session) else {
        return VIEW_PROJECT;
    };
    let (clip_high, clip_low) = clip.as_u64_pair();
    let id_hash = |id: &str| hash_optional_str(Some(id));
    if let Some(camera) = viewport.active_camera_id.as_deref() {
        return mix_key(1, &[clip_high, clip_low, id_hash(camera)]);
    }
    if !session
        .selection
        .is_editing_camera_active(&session.playback, true)
    {
        return VIEW_PROJECT;
    }
    let mut view = mix_key(2, &[clip_high, clip_low]);
    for bits in pack_camera_bits(&viewport.camera) {
        view = mix_key(view, &[u64::from(bits)]);
    }
    for object in &session.selection.object_3d_ids {
        view = mix_key(view, &[id_hash(object)]);
    }
    view
}

/// Camera and overlays that replace the project's own in the current view.
fn render_overrides(
    session: &Session,
    viewport: &ViewportState,
    view: u64,
    frame: i64,
    size: [u32; 2],
) -> Option<RenderOverrides> {
    if view == VIEW_PROJECT {
        return None;
    }
    let clip = selected_single_scene3d_clip_uuid(session)?;
    let [width, height] = size.map(|side| side.max(1) as f32);
    if let Some(camera) = viewport.active_camera_id.as_deref() {
        let params = resolve_scene_camera_override_params(
            session,
            clip,
            camera,
            frame as f64,
            width,
            height,
        )?;
        return Some(RenderOverrides {
            editing_camera_clip_id: Some(clip),
            editing_camera: Some(params),
            selected_object_ids: Vec::new(),
            is_scene_camera_override: true,
        });
    }
    let camera = &viewport.camera;
    Some(RenderOverrides {
        editing_camera_clip_id: Some(clip),
        editing_camera: Some(CameraParams::perspective_look_at(
            camera.position.to_array(),
            camera.target.to_array(),
            [0.0, 1.0, 0.0],
            camera.fov_deg,
            width / height,
            camera.near,
            camera.far,
        )),
        selected_object_ids: session
            .selection
            .object_3d_ids
            .iter()
            .filter_map(|id| Uuid::parse_str(id).ok())
            .collect(),
        is_scene_camera_override: false,
    })
}

impl ZoidCraftApp {
    /// What the viewport should show now.
    pub(crate) fn preview_target(&self) -> PreviewTarget {
        let player_plus = &self.workspace.player_plus;
        let player_plus_enabled = self.session.plugins.is_enabled("player-plus");
        let document = self.session.document();
        let limit = self.renderer.as_ref().map_or_else(
            || wgpu::Limits::default().max_texture_dimension_2d,
            |renderer| renderer.gpu.device.limits().max_texture_dimension_2d,
        );
        let size_at = |adaptive_divisor: u32| {
            let divisor = effective_preview_divisor(
                player_plus_enabled,
                player_plus.preview_quality,
                player_plus.adaptive_quality,
                adaptive_divisor,
                player_plus.exact_effects,
            );
            let (width, height) =
                compute_preview_render_resolution(document.resolution, divisor, limit);
            [width, height]
        };
        let playback = &self.session.playback;
        let length = document.sequence_length.max(1.0).ceil() as i64;
        let range = self.session.work_area();
        let [start, end] = range.map(|frame| frame.ceil() as i64);
        let direction = if !playback.is_playing() {
            0
        } else if playback.speed < 0.0 {
            -1
        } else {
            1
        };
        let mut frame = playback.current_frame_index();
        if direction != 0 && playback.looping && frame == end {
            // The last half frame of a loop already belongs to its first frame.
            frame = start;
        }
        PreviewTarget {
            // Plugin operations (enable, disable, install, update, remove) do not touch the
            // session revision, but frames rendered before them are stale afterwards.
            revision: self
                .session
                .revision()
                .wrapping_add(self.session.plugins.revision().rotate_left(32)),
            composition: document.active_composition_id,
            focus: Focus {
                frame: frame.clamp(0, length - 1),
                start,
                end,
                direction,
                looping: playback.looping,
            },
            length,
            size: size_at(1),
            playback_size: size_at(player_plus.adaptive_divisor),
            view: preview_view(&self.session, &self.viewport),
            rate: document.fps.max(1.0) * playback.speed.abs(),
        }
    }

    /// Lowers the playback resolution while frames take longer than they last, and raises it
    /// again once there is time for four times the pixels.
    fn adapt_playback_quality(&mut self) {
        let player_plus = &mut self.workspace.player_plus;
        if !player_plus.adaptive_quality
            || !self.session.playback.is_playing()
            || !self.session.plugins.is_enabled("player-plus")
        {
            player_plus.adaptive_divisor = 1;
            return;
        }
        let Some(target) = self
            .renderer
            .as_ref()
            .and_then(ViewportGpuPresenter::target)
        else {
            return;
        };
        // In the browser rendering is part of the UI frame, so only that time tells.
        let millis = if cfg!(target_arch = "wasm32") {
            let samples = &self.viewport.last_frame_times;
            (samples.len() >= 6)
                .then(|| samples.iter().copied().sum::<f32>() / samples.len() as f32)
        } else {
            self.renderer
                .as_ref()
                .and_then(|renderer| renderer.render_millis(target.playback_size))
        };
        let Some(millis) = millis else {
            return;
        };
        let budget = (1000.0 / target.rate.max(1.0)) as f32;
        let divisor = player_plus.adaptive_divisor.clamp(1, 8);
        if millis > budget * 1.2 && divisor < 8 {
            player_plus.adaptive_divisor = divisor * 2;
        } else if millis < budget * 0.2 && divisor > 1 {
            player_plus.adaptive_divisor = divisor / 2;
        }
    }

    /// Brings the viewport picture up to date and keeps the preview worker busy.
    pub(crate) fn update_viewport_gpu(&mut self, ctx: &egui::Context) {
        let forced = std::mem::take(&mut self.force_single_render)
            | std::mem::take(&mut self.workspace.player_plus.single_render_requested);
        self.adapt_playback_quality();
        let now = ctx.input(|input| {
            if !input.raw.events.is_empty() || input.pointer.any_down() {
                self.last_input_at = input.time;
            }
            input.time
        });
        let playing = self.session.playback.is_playing();
        let quiet_for = now - self.last_input_at;
        if quiet_for < IDLE_SECONDS && !playing {
            ctx.request_repaint_after(Duration::from_secs_f64(IDLE_SECONDS - quiet_for));
        }
        let player_plus_enabled = self.session.plugins.is_enabled("player-plus");
        let options = PreviewOptions {
            forced,
            drawing_paused: player_plus_enabled && self.workspace.player_plus.drawing_paused,
            idle: !playing && quiet_for >= IDLE_SECONDS && self.active_export.is_none(),
            sharp_upscale: player_plus_enabled && self.workspace.player_plus.sharp_upscale,
            cache_mib: self.workspace.panels.app_settings.preview_cache_mib,
            profile_render_times: self.timeline.render_times_visible,
        };
        let target = self.preview_target();
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        if renderer.worker_profiling_enabled != options.profile_render_times {
            renderer.worker_profiling_enabled = options.profile_render_times;
            #[cfg(not(target_arch = "wasm32"))]
            if !options.profile_render_times {
                renderer
                    .worker
                    .run(|engine| engine.set_render_time_profiling(false));
            }
        }
        let update_result = renderer.update(&self.session, &self.viewport, target, &options);
        let render_time_report = if self.timeline.render_times_visible {
            renderer.render_time_report_for(&target)
        } else {
            None
        };
        if let Some(result) = update_result {
            let _ = self.record_viewport_render_result(result.map(|()| true));
        }
        self.timeline.render_time_report = render_time_report;
    }

    /// Whether the UI changed something the viewport has not taken into account yet.
    pub(crate) fn viewport_needs_update(&self) -> bool {
        let Some(renderer) = &self.renderer else {
            return false;
        };
        let paused = self.session.plugins.is_enabled("player-plus")
            && self.workspace.player_plus.drawing_paused;
        self.force_single_render
            || self.workspace.player_plus.single_render_requested
            || (!paused && renderer.target() != Some(self.preview_target()))
    }

    /// Reads the color of the viewport picture at a normalized position in the background.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sample_viewport_color(
        &mut self,
        property: (String, String),
        norm_x: f32,
        norm_y: f32,
    ) {
        let Some(renderer) = &self.renderer else {
            return;
        };
        let Some(target) = renderer.shown_target() else {
            return;
        };
        let (sender, receiver) = mpsc::channel();
        renderer.run(move |engine| {
            let mut rgba = Vec::new();
            let color = readback_rgba8(&engine.ctx, &target, &mut rgba)
                .map_err(|err| err.to_string())
                .map(|()| read_pixel(&target, &rgba, norm_x, norm_y));
            let _ = sender.send(color);
        });
        self.pending_color_sample = Some((property, receiver));
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_viewport_color(&mut self) {
        let Some((_, receiver)) = &self.pending_color_sample else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the preview renderer stopped".to_owned()),
        };
        let Some(((target_id, property), _)) = self.pending_color_sample.take() else {
            return;
        };
        match result {
            Ok(Some(color)) => self.apply_eyedropper_color(target_id, property, color),
            Ok(None) => {}
            Err(err) => self.show_toast(format!("Failed to sample a color: {err}")),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn sample_viewport_color(
        &mut self,
        (target_id, property): (String, String),
        norm_x: f32,
        norm_y: f32,
    ) {
        let Some(renderer) = &self.renderer else {
            return;
        };
        let Some(target) = renderer.shown_target() else {
            return;
        };
        let gpu = renderer.gpu.clone();
        self.web.enqueue(async move {
            let rgba = zc_render::readback_rgba8_async(&gpu, &target)
                .await
                .map_err(|err| err.to_string())?;
            let color = read_pixel(&target, &rgba, norm_x, norm_y);
            web::finish_with(move |app| {
                if let Some(color) = color {
                    app.apply_eyedropper_color(target_id, property, color);
                }
            })
        });
    }
}
