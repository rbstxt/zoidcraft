//! Renders preview frames away from the UI thread.
//!
//! The UI replaces the whole list of pending jobs every time it runs, so a request that is no
//! longer wanted never starts. At most one job is in flight and only that one can finish late.
//! The browser has no render thread: there the UI runs one job per pass itself.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Condvar;
#[cfg(not(target_arch = "wasm32"))]
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use zc_plugin::PluginRegistry;
use zc_project::Project;
use zc_render::{
    GpuContext, ProjectRenderEngine, RenderError, RenderOverrides, RenderTarget, RenderTimeReport,
};

#[cfg(not(target_arch = "wasm32"))]
use crate::preview_cache::pack_frame;
use crate::preview_cache::unpack_frame;

/// How long finished background frames may wait before the UI takes notice of them.
const BACKGROUND_NOTICE: Duration = Duration::from_millis(50);
#[cfg(not(target_arch = "wasm32"))]
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

/// What the preview renders: the project with the edited composition as its root.
pub(crate) struct LiveProject {
    pub(crate) project: Project,
    pub(crate) plugins: PluginRegistry,
}

pub(crate) struct RenderJob {
    pub(crate) key: u64,
    pub(crate) frame: i64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) live: Arc<LiveProject>,
    pub(crate) overrides: Option<RenderOverrides>,
    /// Counts the frames asked for by the user; `0` for frames rendered ahead of need.
    pub(crate) serial: u64,
    /// Collect per-track and per-clip costs for this frame.
    pub(crate) profile_times: bool,
}

pub(crate) enum Job {
    Render(Box<RenderJob>),
    /// Moves a finished frame into packed main memory.
    #[cfg(not(target_arch = "wasm32"))]
    Pack {
        key: u64,
        target: Arc<RenderTarget>,
    },
    /// Brings a packed frame back to the GPU.
    Unpack {
        key: u64,
        frame: i64,
        width: u32,
        height: u32,
        packed: Arc<[u8]>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobKind {
    Render,
    #[cfg(not(target_arch = "wasm32"))]
    Pack,
    Unpack,
}

type JobId = (JobKind, u64);

impl Job {
    fn id(&self) -> JobId {
        match self {
            Self::Render(job) => (JobKind::Render, job.key),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Pack { key, .. } => (JobKind::Pack, *key),
            Self::Unpack { key, .. } => (JobKind::Unpack, *key),
        }
    }
}

pub(crate) struct Rendered {
    pub(crate) key: u64,
    pub(crate) frame: i64,
    pub(crate) serial: u64,
    pub(crate) target: Arc<RenderTarget>,
    /// Shows a stand-in for media that is still loading.
    pub(crate) provisional: bool,
    /// Time from start to finish on the GPU; `None` for frames that were not rendered.
    pub(crate) render_ms: Option<f32>,
    /// Per-track and per-clip cost of this frame when requested.
    pub(crate) render_times: Option<Arc<RenderTimeReport>>,
}

pub(crate) enum Outcome {
    Frame(Rendered),
    Failed {
        key: u64,
        error: String,
    },
    #[cfg(not(target_arch = "wasm32"))]
    Packed {
        key: u64,
        packed: Arc<[u8]>,
    },
}

/// Work that must run exactly once, such as saving a still.
#[cfg(not(target_arch = "wasm32"))]
type Task = Box<dyn FnOnce(&mut ProjectRenderEngine) + Send>;

enum Work {
    #[cfg(not(target_arch = "wasm32"))]
    Task(Task),
    Job(Job),
}

struct Taken {
    work: Work,
    epoch: u64,
    reset_engine: bool,
}

#[derive(Default)]
struct State {
    #[cfg(not(target_arch = "wasm32"))]
    tasks: VecDeque<Task>,
    plan: VecDeque<Job>,
    /// Jobs taken from the plan whose outcome the UI has not collected yet.
    taken: Vec<JobId>,
    outcomes: Vec<(JobId, Outcome)>,
    /// Bumped by [`PreviewWorker::reset`]; outcomes of older epochs are dropped.
    epoch: u64,
    reset_engine: bool,
    #[cfg(not(target_arch = "wasm32"))]
    stop: bool,
}

struct Shared {
    state: Mutex<State>,
    #[cfg(not(target_arch = "wasm32"))]
    wake: Condvar,
    gpu: GpuContext,
    ui: egui::Context,
    plugin_geometry_provider: Mutex<Option<Arc<dyn zc_render::PluginGeometryProvider>>>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) struct PreviewWorker {
    shared: Arc<Shared>,
    #[cfg(not(target_arch = "wasm32"))]
    thread: Option<JoinHandle<()>>,
    #[cfg(target_arch = "wasm32")]
    runner: Runner,
}

impl PreviewWorker {
    pub(crate) fn new(gpu: GpuContext, ui: egui::Context) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            #[cfg(not(target_arch = "wasm32"))]
            wake: Condvar::new(),
            gpu,
            ui,
            plugin_geometry_provider: Mutex::default(),
        });
        let runner = Runner {
            shared: Arc::clone(&shared),
            engine: None,
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let thread = thread::Builder::new()
                .name("zc-preview".to_owned())
                .spawn(move || runner.run())
                .map_err(|err| tracing::error!("failed to start the preview thread: {err}"))
                .ok();
            Self { shared, thread }
        }
        #[cfg(target_arch = "wasm32")]
        Self { shared, runner }
    }

    /// Replaces everything that has not started yet.
    pub(crate) fn set_plan(&self, jobs: impl IntoIterator<Item = Job>) {
        let mut guard = self.shared.state();
        let state = &mut *guard;
        state.plan.clear();
        for job in jobs {
            if !state.taken.contains(&job.id()) {
                state.plan.push_back(job);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !state.plan.is_empty() {
            self.shared.wake.notify_one();
        }
    }

    /// Whether a job is in flight.
    pub(crate) fn is_busy(&self) -> bool {
        !self.shared.state().taken.is_empty()
    }

    pub(crate) fn take_outcomes(&self) -> Vec<Outcome> {
        let mut state = self.shared.state();
        let outcomes = std::mem::take(&mut state.outcomes);
        state
            .taken
            .retain(|id| !outcomes.iter().any(|(done, _)| done == id));
        drop(state);
        outcomes.into_iter().map(|(_, outcome)| outcome).collect()
    }

    /// Forgets all jobs and outcomes, and what the engine has loaded, because files or tools the
    /// project reads changed behind its back.
    pub(crate) fn reset(&self) {
        let mut state = self.shared.state();
        state.plan.clear();
        state.taken.clear();
        state.outcomes.clear();
        state.epoch += 1;
        state.reset_engine = true;
    }

    /// Installs the application plugin geometry provider on every engine the worker creates.
    pub(crate) fn set_plugin_geometry_provider(
        &self,
        provider: Arc<dyn zc_render::PluginGeometryProvider>,
    ) {
        if let Ok(mut slot) = self.shared.plugin_geometry_provider.lock() {
            *slot = Some(provider);
        }
    }

    /// Runs `task` before any further preview frame. It is dropped unrun if the engine cannot be
    /// created.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn run(&self, task: impl FnOnce(&mut ProjectRenderEngine) + Send + 'static) {
        self.shared.state().tasks.push_back(Box::new(task));
        self.shared.wake.notify_one();
    }

    /// Runs the next planned job on the calling thread. Returns whether there was one.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn run_next(&mut self) -> bool {
        let Some(work) = Runner::take_work(&mut self.shared.state()) else {
            return false;
        };
        self.runner.perform(work);
        true
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for PreviewWorker {
    fn drop(&mut self) {
        {
            let mut state = self.shared.state();
            state.plan.clear();
            state.stop = true;
        }
        self.shared.wake.notify_one();
        if let Some(thread) = self.thread.take() {
            let deadline = Instant::now() + SHUTDOWN_WAIT;
            while !thread.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

struct Runner {
    shared: Arc<Shared>,
    engine: Option<ProjectRenderEngine>,
}

impl Runner {
    #[cfg(not(target_arch = "wasm32"))]
    fn run(mut self) {
        let shared = Arc::clone(&self.shared);
        loop {
            let mut state = shared.state();
            let work = loop {
                if let Some(work) = Self::take_work(&mut state) {
                    break work;
                }
                if state.stop {
                    return;
                }
                state = shared
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            };
            drop(state);
            self.perform(work);
        }
    }

    fn take_work(state: &mut State) -> Option<Taken> {
        #[cfg(not(target_arch = "wasm32"))]
        let task = state.tasks.pop_front().map(Work::Task);
        #[cfg(target_arch = "wasm32")]
        let task = None;
        let work = match task {
            Some(task) => task,
            None => {
                let job = state.plan.pop_front()?;
                state.taken.push(job.id());
                Work::Job(job)
            }
        };
        Some(Taken {
            work,
            epoch: state.epoch,
            reset_engine: std::mem::take(&mut state.reset_engine),
        })
    }

    fn perform(&mut self, taken: Taken) {
        if taken.reset_engine
            && let Some(engine) = &mut self.engine
        {
            engine.invalidate_caches();
        }
        let job = match taken.work {
            #[cfg(not(target_arch = "wasm32"))]
            Work::Task(task) => {
                let _ = self.guarded(|runner| runner.engine().map(task));
                self.shared.ui.request_repaint();
                return;
            }
            Work::Job(job) => job,
        };
        let id = job.id();
        let wanted_now = match &job {
            Job::Render(job) => job.serial != 0,
            Job::Unpack { .. } => true,
            #[cfg(not(target_arch = "wasm32"))]
            Job::Pack { .. } => false,
        };
        let outcome = self
            .guarded(|runner| runner.perform_job(job))
            .unwrap_or_else(|error| Outcome::Failed { key: id.1, error });
        let mut state = self.shared.state();
        if state.epoch != taken.epoch {
            return;
        }
        state.outcomes.push((id, outcome));
        let out_of_work = state.plan.is_empty();
        drop(state);
        if wanted_now || out_of_work {
            self.shared.ui.request_repaint();
        } else {
            self.shared.ui.request_repaint_after(BACKGROUND_NOTICE);
        }
    }

    /// Runs `work` so that a defect in one frame does not end the preview for the session.
    fn guarded<R>(
        &mut self,
        work: impl FnOnce(&mut Self) -> Result<R, RenderError>,
    ) -> Result<R, String> {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(self)));
        match result {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(err)) => Err(err.to_string()),
            Err(_) => {
                self.engine = None;
                Err("The preview renderer stopped unexpectedly".to_owned())
            }
        }
    }

    fn engine(&mut self) -> Result<&mut ProjectRenderEngine, RenderError> {
        if self.engine.is_none() {
            let mut engine = ProjectRenderEngine::from_context(self.shared.gpu.clone())?;
            engine.set_interactive();
            if let Ok(slot) = self.shared.plugin_geometry_provider.lock()
                && let Some(provider) = slot.as_ref()
            {
                engine.set_plugin_geometry_provider(Some(Arc::clone(provider)));
            }
            self.engine = Some(engine);
        }
        Ok(self.engine.as_mut().expect("engine was just created"))
    }

    fn perform_job(&mut self, job: Job) -> Result<Outcome, RenderError> {
        let gpu = self.shared.gpu.clone();
        match job {
            Job::Render(job) => {
                let started = Instant::now();
                let engine = self.engine()?;
                engine.set_render_time_profiling(job.profile_times);
                engine.render_frame_to_texture_with_overrides(
                    &job.live.project,
                    &job.live.plugins,
                    job.frame as f64,
                    job.width,
                    job.height,
                    job.overrides.as_ref(),
                )?;
                let target = RenderTarget::new(
                    &gpu,
                    job.width,
                    job.height,
                    wgpu::TextureFormat::Rgba8Unorm,
                    Some("zc-preview-frame"),
                )?;
                engine.blit_output_to(&target);
                let provisional = engine.output_is_provisional();
                let render_times = if job.profile_times {
                    engine.take_render_time_report().map(Arc::new)
                } else {
                    None
                };
                // The next job starts only when this frame is really done, so that a newer
                // request never queues up on the GPU behind work nobody needs.
                #[cfg(not(target_arch = "wasm32"))]
                gpu.wait_until_done()?;
                Ok(Outcome::Frame(Rendered {
                    key: job.key,
                    frame: job.frame,
                    serial: job.serial,
                    target: Arc::new(target),
                    provisional,
                    render_ms: Some(started.elapsed().as_secs_f32() * 1000.0),
                    render_times,
                }))
            }
            #[cfg(not(target_arch = "wasm32"))]
            Job::Pack { key, target } => {
                let mut pixels = Vec::new();
                zc_render::readback_rgba8(&gpu, &target, &mut pixels)?;
                Ok(Outcome::Packed {
                    key,
                    packed: pack_frame(&pixels, target.width as usize),
                })
            }
            Job::Unpack {
                key,
                frame,
                width,
                height,
                packed,
            } => {
                let pixels = unpack_frame(&packed, width as usize, height as usize);
                let target =
                    gpu.create_rgba8_texture("zc-preview-frame", width, height, &pixels)?;
                Ok(Outcome::Frame(Rendered {
                    key,
                    frame,
                    serial: 0,
                    target: Arc::new(target),
                    provisional: false,
                    render_ms: None,
                    render_times: None,
                }))
            }
        }
    }
}
