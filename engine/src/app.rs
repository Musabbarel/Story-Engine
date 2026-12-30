//! What the `story-engine` commands run: benchmark, headless pictures, and the live view in a window.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::Vec3;
use serde::Serialize;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use crate::core::error::{self, EngineError, Errors};
use crate::core::measure::{self, Scope, Scopes};
use crate::core::pacing::{Pacer, TARGET_FPS};
use crate::render::night::{NightFeatures, NightScene};
use crate::render::scene::{SampleScene, StressScene};
use crate::render::{
    Camera, DrawList, Environment, FrameStats, GpuMemory, GpuTimes, Layers, Outcome, RenderConfig, Renderer,
    validation_messages,
};

/// Default output size of headless runs, and the window size asked for.
pub const OUTPUT_SIZE: (u32, u32) = (1280, 720);
const ALLOC_SCOPE: &str = "rust heap allocations on the main thread inside the frame; driver/C allocations not counted";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SceneKind {
    Empty,
    Sample,
    Stress { triangles: u32, draws: u32 },
    Night { features: NightFeatures },
}

impl std::fmt::Display for SceneKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("empty"),
            Self::Sample => f.write_str("sample"),
            Self::Stress { .. } => f.write_str("stress"),
            Self::Night { features } => write!(f, "night ({features})"),
        }
    }
}

/// How the 3D image of a built-in scene is made. The default is that of `RenderConfig`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Picture {
    pub size: RenderSize,
    /// `RenderConfig::anti_alias`
    pub anti_alias: bool,
    /// `RenderConfig::smooth_textures`
    pub smooth_textures: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RenderSize {
    #[default]
    Default,
    Fixed(u32, u32),
    /// `RenderConfig::native`
    Native,
}

impl Picture {
    /// Leaves what was not asked for.
    pub fn apply(self, config: &mut RenderConfig) {
        config.anti_alias |= self.anti_alias;
        config.smooth_textures |= self.smooth_textures;
        match self.size {
            RenderSize::Default => {}
            RenderSize::Fixed(w, h) => (config.native, config.internal_size) = (false, (w, h)),
            RenderSize::Native => config.native = true,
        }
    }
}

/// A renderer with a built-in scene. Frames run on a 60 Hz scene clock.
struct Stage {
    renderer: Renderer,
    content: Content,
    draws: DrawList,
}

enum Content {
    Empty(Camera),
    Sample(SampleScene),
    /// The draw list never changes.
    Stress(Camera),
    Night(Box<NightScene>),
}

impl Stage {
    /// `size` counts without a window.
    fn new(kind: SceneKind, picture: Picture, window: Option<&Window>, size: (u32, u32)) -> Result<Self, EngineError> {
        let mut config = match kind {
            SceneKind::Night { features } => {
                RenderConfig { mirror_scale: if features.mirror() { 0.5 } else { 0.0 }, ..NightScene::config() }
            }
            _ => RenderConfig::default(),
        };
        if let SceneKind::Stress { triangles, draws } = kind {
            // Room for whatever was asked. The worst case is one triangle per draw: 4 vertices, 3 indices.
            config.max_materials = config.max_materials.max(draws as usize);
            config.max_instances = config.max_instances.max(draws as usize);
            config.max_vertices = config.max_vertices.max(triangles.saturating_mul(2));
            config.max_indices = config.max_indices.max(triangles.saturating_mul(6));
        }
        picture.apply(&mut config);
        let mut renderer = match window {
            Some(w) => Renderer::new(w, &config)?,
            None => Renderer::headless(size, &config)?,
        };
        let r = &mut renderer;
        let (content, draws) = match kind {
            SceneKind::Empty => {
                let eye = Vec3::new(0.0, 0.0, 3.0);
                let camera = Camera::perspective(eye, Vec3::ZERO, Vec3::Y, 1.0, r.aspect(), 0.1, 100.0);
                (Content::Empty(camera), DrawList::with_capacity(0))
            }
            SceneKind::Sample => {
                (Content::Sample(SampleScene::build(r)?), DrawList::with_capacity(SampleScene::MAX_DRAWS))
            }
            SceneKind::Stress { triangles, draws } => {
                let s = StressScene::build(r, triangles, draws)?;
                (Content::Stress(s.camera), s.draws)
            }
            SceneKind::Night { features } => {
                let mut scene = Box::new(NightScene::build(r, features)?);
                scene.prepare_ui(r, r.output_size())?;
                (Content::Night(scene), DrawList::with_capacity(NightScene::DRAWS))
            }
        };
        Ok(Self { renderer, content, draws })
    }

    /// Draws frame number `frame` of the scene clock. `orbit` = angle of the moving camera, or `None` for
    /// the fixed one.
    fn draw(
        &mut self,
        size: (u32, u32),
        frame: u32,
        orbit: Option<f32>,
        scopes: &mut Scopes,
    ) -> Result<Outcome, EngineError> {
        let aspect = self.renderer.aspect();
        let (fixed, moving) = match &self.content {
            Content::Empty(c) => (c, None),
            Content::Sample(s) => (&s.camera, orbit.map(|a| s.orbit(a, aspect))),
            Content::Stress(c) => (c, orbit.map(|a| StressScene::orbit(a, aspect))),
            Content::Night(s) => (&s.camera, orbit.map(|a| s.orbit(a, aspect))),
        };
        let camera = moving.unwrap_or(*fixed);
        let env = Environment::default();
        match &mut self.content {
            Content::Empty(_) | Content::Stress(_) => {}
            Content::Sample(s) => s.populate(frame, &mut self.draws)?,
            Content::Night(s) => {
                s.prepare_ui(&mut self.renderer, size)?;
                let env = s.populate(frame as f32 / TARGET_FPS as f32, &camera, &mut self.draws)?;
                return s.with_layers(&camera, |layers| {
                    self.renderer.draw(size, &camera, &env, &self.draws, layers, scopes)
                });
            }
        }
        self.renderer.draw(size, &camera, &env, &self.draws, &Layers::default(), scopes)
    }
}

pub struct BenchOptions {
    pub frames: u32,
    pub warmup: u32,
    pub scene: SceneKind,
    pub picture: Picture,
    /// No window.
    pub headless: bool,
    /// Output size without a window, and the window size asked for.
    pub size: (u32, u32),
}

#[derive(Serialize)]
pub struct MeanP99Max {
    pub mean: f64,
    pub p99: f64,
    pub max: f64,
}

impl MeanP99Max {
    fn of(v: &[f64]) -> Self {
        Self { mean: measure::mean(v), p99: measure::percentile(v, 99.0), max: measure::max(v) }
    }

    fn text(&self) -> String {
        format!("mean {:.3}  p99 {:.3}  max {:.3}", self.mean, self.p99, self.max)
    }
}

#[derive(Serialize)]
pub struct Allocs {
    pub per_frame_max: u64,
    pub total: u64,
    pub scope: &'static str,
}

#[derive(Serialize)]
pub struct GpuPasses {
    pub shadow: MeanP99Max,
    /// The picture in mirrors.
    pub mirror: MeanP99Max,
    /// The whole 3D pass, with `custom` and `sky`.
    pub forward: MeanP99Max,
    /// Custom material shaders by name.
    pub custom: BTreeMap<String, MeanP99Max>,
    /// Sky, blob shadows and particles.
    pub sky: MeanP99Max,
    /// Bloom, tone and upscale.
    pub post: MeanP99Max,
    pub ui: MeanP99Max,
}

#[derive(Serialize)]
pub struct BenchReport {
    pub scene: String,
    pub device: String,
    pub resolution: [u32; 2],
    pub internal_resolution: [u32; 2],
    pub present_mode: String,
    pub monitor_refresh_hz: Option<f64>,
    pub validation: &'static str,
    pub validation_messages: u32,
    pub build: &'static str,
    pub target_fps: u32,
    pub warmup_frames: u32,
    pub frames: u32,
    pub frame_ms: MeanP99Max,
    pub fps: f64,
    /// Whole frame section: fence wait + acquire + cull, sort and record + submit + present.
    pub cpu_ms: MeanP99Max,
    /// cpu_ms without the time spent blocked in fence wait and image acquire.
    pub cpu_work_ms: MeanP99Max,
    /// Mean time blocked in fence wait and image acquire.
    pub cpu_blocked_ms: f64,
    /// CPU time of the main thread inside the frame section: steady when other programs load the machine.
    pub cpu_thread_ms: Option<MeanP99Max>,
    /// None when the queue does not support timestamps.
    pub gpu_ms: Option<MeanP99Max>,
    pub gpu_pass_ms: Option<GpuPasses>,
    pub draw: FrameStats,
    pub gpu_memory: GpuMemory,
    pub late_pipelines: u64,
    pub allocs: Allocs,
}

impl BenchReport {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("report serializes")
    }

    pub fn to_text(&self) -> String {
        let gpu = |v: Option<&MeanP99Max>| v.map_or("unsupported".into(), MeanP99Max::text);
        let passes = self.gpu_pass_ms.as_ref();
        let hz = self.monitor_refresh_hz.map_or("unknown".into(), |h| format!("{h:.2} Hz"));
        let mib = |b: u64| b as f64 / (1024.0 * 1024.0);
        let d = &self.draw;
        [
            format!("scene:         {}", self.scene),
            format!("device:        {}", self.device),
            format!("resolution:    {:?} from {:?}", self.resolution, self.internal_resolution),
            format!("present:       {} (monitor {hz})", self.present_mode),
            format!(
                "build:         {} (validation {}, {} messages)",
                self.build, self.validation, self.validation_messages
            ),
            format!(
                "frames:        {} measured after {} warm-up (target {} FPS)",
                self.frames, self.warmup_frames, self.target_fps
            ),
            format!("frame ms:      {}", self.frame_ms.text()),
            format!("fps:           {:.2}", self.fps),
            format!("cpu ms:        {}", self.cpu_ms.text()),
            format!(
                "cpu work ms:   {}  (blocked in wait/acquire: {:.3})",
                self.cpu_work_ms.text(),
                self.cpu_blocked_ms
            ),
            format!("cpu thread ms: {}", gpu(self.cpu_thread_ms.as_ref())),
            format!("gpu ms:        {}", gpu(self.gpu_ms.as_ref())),
            format!("  shadow:      {}", gpu(passes.map(|p| &p.shadow))),
            format!("  mirror:      {}", gpu(passes.map(|p| &p.mirror))),
            format!("  forward:     {}", gpu(passes.map(|p| &p.forward))),
            format!("    sky+blobs: {}", gpu(passes.map(|p| &p.sky))),
            passes.map_or(String::new(), |p| {
                p.custom.iter().map(|(name, ms)| format!("    {name}: {}\n", ms.text())).collect()
            }) + &format!("  post:        {}", gpu(passes.map(|p| &p.post))),
            format!("  ui:          {}", gpu(passes.map(|p| &p.ui))),
            format!(
                "draw:          {} calls, {} instances, {} triangles, {} culled, {} rejected",
                d.draw_calls, d.instances, d.triangles, d.culled, d.rejected
            ),
            format!(
                "shadow map:    {} casters in {} calls, {} blob shadows",
                d.shadow_casters, d.shadow_draw_calls, d.blobs
            ),
            format!(
                "mirror:        {} instances in {} calls, {} triangles",
                d.mirror_instances, d.mirror_draw_calls, d.mirror_triangles
            ),
            format!("               {} poses, {} coarse, {} particles", d.poses, d.low_detail, d.particles),
            format!(
                "gpu memory:    {:.1} MiB used of {:.1} MiB reserved",
                mib(self.gpu_memory.used_bytes),
                mib(self.gpu_memory.reserved_bytes)
            ),
            format!("late pipelines: {}", self.late_pipelines),
            format!(
                "allocs/frame:  max {}  total {}  ({})",
                self.allocs.per_frame_max, self.allocs.total, self.allocs.scope
            ),
        ]
        .join("\n")
    }
}

/// A stage, and the measurements of its frames.
struct Bench {
    stage: Stage,
    pacer: Pacer,
    scopes: Scopes,
    drawn: u32,
    warmup_left: u32,
    last_start: Option<Instant>,
    /// Preallocated so that recording a sample never allocates.
    frame_ms: Vec<f64>,
    cpu_ms: Vec<f64>,
    blocked_ms: Vec<f64>,
    thread_ms: Vec<f64>,
    gpu: Vec<GpuTimes>,
    allocs: Vec<u64>,
}

impl Bench {
    /// `frames` = how many samples there is room for.
    fn new(stage: Stage, warmup: u32, frames: u32) -> Self {
        let samples = || Vec::with_capacity(frames as usize);
        Self {
            stage,
            pacer: Pacer::new(TARGET_FPS, Instant::now()),
            scopes: Scopes::default(),
            drawn: 0,
            warmup_left: warmup,
            last_start: None,
            frame_ms: samples(),
            cpu_ms: samples(),
            blocked_ms: samples(),
            thread_ms: samples(),
            gpu: Vec::with_capacity(frames as usize),
            allocs: Vec::with_capacity(frames as usize),
        }
    }

    fn frame(&mut self, size: (u32, u32), orbit: Option<f32>) -> Result<(), EngineError> {
        self.pacer.wait();

        // Frame section: from here until present returns. Filling the draw list is part of a real frame.
        let start = Instant::now();
        measure::section_begin();
        let t = self.scopes.begin();
        let cpu_before = measure::thread_cpu_ms();
        let result = self.stage.draw(size, self.drawn, orbit, &mut self.scopes);
        let thread_ms = measure::thread_cpu_ms().zip(cpu_before).map(|(after, before)| after - before);
        self.scopes.end(Scope::Frame, t);
        let allocs = measure::section_end();
        self.drawn = self.drawn.wrapping_add(1);

        if result? == Outcome::Skipped {
            self.last_start = None;
            return Ok(());
        }
        let interval = self.last_start.replace(start).map(|p| start.duration_since(p).as_secs_f64() * 1e3);
        let gpu = self.stage.renderer.take_gpu_times();
        if self.warmup_left > 0 {
            self.warmup_left -= 1;
            return Ok(());
        }
        let Some(interval) = interval else { return Ok(()) };
        let s = &self.scopes;
        self.frame_ms.push(interval);
        self.cpu_ms.push(s.last_ms(Scope::Frame));
        // Headless frames have no acquire; its last value then stays 0.
        self.blocked_ms.push(s.last_ms(Scope::FenceWait) + s.last_ms(Scope::Acquire));
        self.thread_ms.extend(thread_ms);
        self.allocs.push(allocs);
        self.gpu.extend(gpu);
        Ok(())
    }

    fn cpu_work(&self) -> Vec<f64> {
        self.cpu_ms.iter().zip(&self.blocked_ms).map(|(c, b)| c - b).collect()
    }

    fn clear_samples(&mut self) {
        for samples in [&mut self.frame_ms, &mut self.cpu_ms, &mut self.blocked_ms, &mut self.thread_ms] {
            samples.clear();
        }
        self.gpu.clear();
        self.allocs.clear();
    }

    fn done(&self, opts: &BenchOptions) -> bool {
        self.done_after(opts.frames)
    }

    fn done_after(&self, frames: u32) -> bool {
        self.frame_ms.len() as u32 >= frames
    }

    fn report(&self, opts: &BenchOptions, monitor_refresh_hz: Option<f64>) -> BenchReport {
        let r = &self.stage.renderer;
        let work = self.cpu_work();
        let gpu = |ms: &dyn Fn(&GpuTimes) -> f64| MeanP99Max::of(&self.gpu.iter().map(ms).collect::<Vec<_>>());
        let has_gpu = !self.gpu.is_empty();
        let custom = r.custom_shader_names().iter().enumerate();
        let frame_ms = MeanP99Max::of(&self.frame_ms);
        BenchReport {
            scene: opts.scene.to_string(),
            device: r.device_name().into(),
            resolution: r.output_size().into(),
            internal_resolution: r.internal_size().into(),
            present_mode: r.present_mode(),
            monitor_refresh_hz,
            validation: r.validation(),
            validation_messages: validation_messages(),
            build: if cfg!(debug_assertions) { "dev" } else { "release" },
            target_fps: TARGET_FPS,
            warmup_frames: opts.warmup,
            frames: opts.frames,
            fps: 1000.0 / frame_ms.mean,
            frame_ms,
            cpu_ms: MeanP99Max::of(&self.cpu_ms),
            cpu_work_ms: MeanP99Max::of(&work),
            cpu_blocked_ms: measure::mean(&self.blocked_ms),
            cpu_thread_ms: (!self.thread_ms.is_empty()).then(|| MeanP99Max::of(&self.thread_ms)),
            gpu_ms: has_gpu.then(|| gpu(&|g| g.total_ms)),
            gpu_pass_ms: has_gpu.then(|| GpuPasses {
                shadow: gpu(&|g| g.shadow_ms),
                mirror: gpu(&|g| g.mirror_ms),
                forward: gpu(&|g| g.forward_ms),
                custom: custom.map(|(i, name)| (name.clone(), gpu(&|g| g.custom_ms[i]))).collect(),
                sky: gpu(&|g| g.sky_ms),
                post: gpu(&|g| g.post_ms),
                ui: gpu(&|g| g.ui_ms),
            }),
            draw: r.stats(),
            gpu_memory: r.gpu_memory(),
            late_pipelines: r.late_pipelines(),
            allocs: Allocs {
                per_frame_max: self.allocs.iter().copied().max().unwrap_or(0),
                total: self.allocs.iter().sum(),
                scope: ALLOC_SCOPE,
            },
        }
    }
}

/// Live view state.
struct View {
    scene: SceneKind,
    picture: Picture,
    angle: f32,
    paused: bool,
    title_at: Instant,
}

/// Seconds for one round of the camera.
const ORBIT_SECONDS: f32 = 60.0;
const TITLE_EVERY: Duration = Duration::from_millis(500);

impl View {
    fn title(&self, b: &Bench) -> String {
        let mut title = format!("story-engine {}", self.scene.to_string().split(' ').next().unwrap_or_default());
        if let SceneKind::Night { features } = self.scene {
            let on: Vec<&str> = NightFeatures::KEYS.iter().filter(|k| features.contains(k.2)).map(|k| k.1).collect();
            title += &format!(" [{}]", on.join(", "));
        }
        if self.paused {
            title += " paused";
        }
        let gpu: Vec<f64> = b.gpu.iter().map(|g| g.total_ms).collect();
        let (frame, cpu, gpu) = (measure::mean(&b.frame_ms), measure::mean(&b.cpu_work()), measure::mean(&gpu));
        if frame > 0.0 {
            title += &format!(" | {:.0} FPS | CPU {cpu:.2} ms | GPU {gpu:.2} ms", 1000.0 / frame);
        }
        title
    }
}

enum Mode {
    Bench(BenchOptions),
    View(View),
}

struct App {
    mode: Mode,
    // Declared before `window`: the renderer must drop first.
    bench: Option<Bench>,
    window: Option<Window>,
    report: Option<BenchReport>,
    error: Option<EngineError>,
}

impl App {
    fn new(mode: Mode) -> Self {
        Self { mode, bench: None, window: None, report: None, error: None }
    }

    fn run(mut self) -> Result<Self, EngineError> {
        let win = |what: &str, e: String| EngineError::new(error::WINDOW_FAILED, what, e, "event loop running");
        let event_loop = EventLoop::new().map_err(|e| win("EventLoop::new", e.to_string()))?;
        event_loop.run_app(&mut self).map_err(|e| win("run_app", e.to_string()))?;
        match self.error.take() {
            Some(e) => Err(e),
            None => Ok(self),
        }
    }

    fn fail(&mut self, el: &ActiveEventLoop, e: EngineError) {
        self.error = Some(e);
        el.exit();
    }

    /// Builds renderer and scene for the current mode. An older one is dropped first: a window can
    /// only have one.
    fn start(&mut self) -> Result<(), EngineError> {
        self.bench = None;
        let (scene, picture, warmup, frames) = match &self.mode {
            Mode::Bench(o) => (o.scene, o.picture, o.warmup, o.frames),
            // Samples live from one title to the next. Twice the expected number leaves room.
            Mode::View(v) => (v.scene, v.picture, 0, TARGET_FPS),
        };
        let stage = Stage::new(scene, picture, self.window.as_ref(), OUTPUT_SIZE)?;
        self.bench = Some(Bench::new(stage, warmup, frames));
        Ok(())
    }

    fn key(&mut self, el: &ActiveEventLoop, key: KeyCode) {
        let Mode::View(view) = &mut self.mode else { return };
        // In the order of `NightFeatures::KEYS`.
        const SWITCHES: [KeyCode; NightFeatures::KEYS.len()] = [
            KeyCode::Digit1,
            KeyCode::Digit2,
            KeyCode::Digit3,
            KeyCode::Digit4,
            KeyCode::Digit5,
            KeyCode::Digit6,
            KeyCode::Digit7,
            KeyCode::Digit8,
            KeyCode::Digit9,
            KeyCode::Digit0,
            KeyCode::KeyB,
            KeyCode::KeyC,
            KeyCode::KeyH,
            KeyCode::KeyL,
            KeyCode::KeyM,
            KeyCode::KeyP,
            KeyCode::KeyU,
            KeyCode::KeyW,
        ];
        match key {
            KeyCode::Escape => el.exit(),
            KeyCode::Space => view.paused = !view.paused,
            _ => {
                let (Some(i), SceneKind::Night { features }) =
                    (SWITCHES.iter().position(|&d| d == key), &mut view.scene)
                else {
                    return;
                };
                *features = features.toggled(NightFeatures::KEYS[i].2);
                // Materials are fixed once made, so the scene is built again. The clock goes on.
                let drawn = self.bench.as_ref().map_or(0, |b| b.drawn);
                match self.start() {
                    Ok(()) => self.bench.iter_mut().for_each(|b| b.drawn = drawn),
                    Err(e) => self.fail(el, e),
                }
            }
        }
    }
}

fn refresh_hz(window: &Window) -> Option<f64> {
    window.current_monitor()?.refresh_rate_millihertz().map(|m| f64::from(m) / 1000.0)
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let size = match &self.mode {
            Mode::Bench(o) => o.size,
            Mode::View(_) => OUTPUT_SIZE,
        };
        let size = PhysicalSize::new(size.0, size.1);
        match el.create_window(Window::default_attributes().with_title("story-engine").with_inner_size(size)) {
            Ok(w) => self.window = Some(w),
            Err(e) => {
                let e = EngineError::new(error::WINDOW_FAILED, "create_window", e.to_string(), "window created");
                return self.fail(el, e);
            }
        }
        if let Err(e) = self.start() {
            self.fail(el, e);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) => {
                if let Some(b) = &mut self.bench {
                    b.stage.renderer.mark_resized();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() && !event.repeat => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    self.key(el, key);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let (Some(window), Some(bench), false) = (&self.window, &mut self.bench, el.exiting()) else {
            return;
        };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            // Minimized: sleep until the next window event instead of spinning.
            el.set_control_flow(ControlFlow::Wait);
            bench.last_start = None;
            return;
        }
        el.set_control_flow(ControlFlow::Poll);
        let orbit = match &self.mode {
            Mode::Bench(_) => None,
            Mode::View(v) => Some(v.angle),
        };
        if let Err(e) = bench.frame((size.width, size.height), orbit) {
            return self.fail(el, e);
        }
        match &mut self.mode {
            Mode::Bench(opts) => {
                if bench.done(opts) {
                    // Asked now, not at window creation: Wayland does not know the monitor that early.
                    self.report = Some(bench.report(opts, refresh_hz(window)));
                    el.exit();
                }
            }
            Mode::View(view) => {
                if !view.paused {
                    let step = std::f32::consts::TAU / (ORBIT_SECONDS * TARGET_FPS as f32);
                    view.angle = (view.angle + step) % std::f32::consts::TAU;
                }
                // The length check keeps the sample lists from ever growing.
                if view.title_at.elapsed() >= TITLE_EVERY || bench.done_after(TARGET_FPS) {
                    window.set_title(&view.title(bench));
                    bench.clear_samples();
                    view.title_at = Instant::now();
                }
            }
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.bench = None;
        self.window = None;
    }
}

/// Opens a window and shows a scene until it is closed or Escape is pressed.
#[doc(hidden)]
pub fn run_view(scene: SceneKind, picture: Picture) -> Result<(), EngineError> {
    let view = View { scene, picture, angle: 0.0, paused: false, title_at: Instant::now() };
    App::new(Mode::View(view)).run().map(|_| ())
}

/// Key list of the live view.
pub fn view_keys(scene: SceneKind) -> String {
    let mut keys = "Escape  close\nSpace   stop or start the camera\n".to_owned();
    if let SceneKind::Night { .. } = scene {
        for (key, name, _) in NightFeatures::KEYS {
            keys += &format!("{key}       {name}\n");
        }
    }
    keys + "The window title shows what is on, FPS, CPU and GPU time."
}

/// Renders `warmup + frames` frames paced to 60 FPS and reports.
#[doc(hidden)]
pub fn run_bench(opts: BenchOptions) -> Result<BenchReport, EngineError> {
    let frames = opts.frames;
    if opts.headless {
        let mut bench = Bench::new(Stage::new(opts.scene, opts.picture, None, opts.size)?, opts.warmup, frames);
        while !bench.done(&opts) {
            bench.frame(opts.size, None)?;
        }
        return Ok(bench.report(&opts, None));
    }
    App::new(Mode::Bench(opts)).run()?.report.ok_or_else(|| {
        let limit = format!("{frames} frames");
        EngineError::new(error::BENCH_INCOMPLETE, "window closed", "fewer frames", limit)
    })
}

pub struct RunOptions {
    pub scene: SceneKind,
    pub picture: Picture,
    pub frames: u32,
    pub size: (u32, u32),
    pub screenshot: Option<PathBuf>,
    /// Frame to capture, 1 to `frames`.
    pub at: u32,
}

/// Holds no timings: two runs with the same options give the same report on the same machine.
#[derive(Serialize)]
pub struct RunReport {
    pub scene: String,
    pub device: String,
    pub frames: u32,
    pub resolution: [u32; 2],
    pub internal_resolution: [u32; 2],
    pub screenshot: Option<Screenshot>,
    /// Counts of the last frame.
    pub draw: FrameStats,
    pub gpu_memory: GpuMemory,
    pub late_pipelines: u64,
    pub validation: &'static str,
    pub validation_messages: u32,
    pub allocs: Allocs,
}

#[derive(Serialize)]
pub struct Screenshot {
    pub path: PathBuf,
    pub frame: u32,
}

impl RunReport {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("report serializes")
    }
}

/// Renders a built-in scene without a window, as fast as possible. The scene clock runs at 60 frames per second.
#[doc(hidden)]
pub fn run_headless(opts: RunOptions) -> Result<RunReport, EngineError> {
    let mut stage = Stage::new(opts.scene, opts.picture, None, opts.size)?;
    let mut scopes = Scopes::default();
    let (mut per_frame_max, mut total) = (0, 0);
    let mut screenshot = None;
    for frame in 1..=opts.frames {
        measure::section_begin();
        let drawn = stage.draw(opts.size, frame, None, &mut scopes);
        let allocs = measure::section_end();
        drawn?;
        per_frame_max = allocs.max(per_frame_max);
        total += allocs;
        if let Some(path) = opts.screenshot.as_ref().filter(|_| frame == opts.at) {
            stage.renderer.save_png(path)?;
            screenshot = Some(Screenshot { path: path.clone(), frame });
        }
    }
    let r = &stage.renderer;
    Ok(RunReport {
        scene: opts.scene.to_string(),
        device: r.device_name().into(),
        frames: opts.frames,
        resolution: r.output_size().into(),
        internal_resolution: r.internal_size().into(),
        screenshot,
        draw: r.stats(),
        gpu_memory: r.gpu_memory(),
        late_pipelines: r.late_pipelines(),
        validation: r.validation(),
        validation_messages: validation_messages(),
        allocs: Allocs { per_frame_max, total, scope: ALLOC_SCOPE },
    })
}

/// A program with its own frame loop, on the window and 60 FPS pacing of this module. It owns its
/// renderer; the simulation step (`core::step`) is its own business.
pub trait Program {
    /// The window exists: build the renderer.
    fn start(&mut self, window: &Window) -> Result<(), Errors>;
    fn window_event(&mut self, window: &Window, event: &WindowEvent);
    fn device_event(&mut self, event: &DeviceEvent);
    /// Frames per second to pace to. Only whole divisors of the monitor's rate look even.
    fn frame_limit(&self) -> u32 {
        TARGET_FPS
    }
    /// One paced frame. `false` closes the program.
    fn frame(&mut self, window: &Window) -> Result<bool, Errors>;
    /// Drop whatever draws into the window: it closes next.
    fn stop(&mut self);
}

struct Host<'a> {
    program: &'a mut dyn Program,
    title: &'a str,
    size: (u32, u32),
    window: Option<Window>,
    pacer: Pacer,
    error: Option<Errors>,
}

impl Host<'_> {
    fn fail(&mut self, el: &ActiveEventLoop, e: impl Into<Errors>) {
        self.error = Some(e.into());
        el.exit();
    }
}

impl ApplicationHandler for Host<'_> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let size = PhysicalSize::new(self.size.0, self.size.1);
        match el.create_window(Window::default_attributes().with_title(self.title).with_inner_size(size)) {
            Ok(window) => {
                let started = self.program.start(&window);
                self.window = Some(window);
                if let Err(e) = started {
                    self.fail(el, e);
                }
            }
            Err(e) => {
                let e = EngineError::new(error::WINDOW_FAILED, "create_window", e.to_string(), "window created");
                self.fail(el, e);
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(window) = &self.window else { return };
        self.program.window_event(window, &event);
        if matches!(event, WindowEvent::CloseRequested) {
            el.exit();
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        self.program.device_event(&event);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let (Some(window), false) = (&self.window, el.exiting()) else { return };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            // Minimized: sleep until the next window event instead of spinning.
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        el.set_control_flow(ControlFlow::Poll);
        self.pacer.set_fps(self.program.frame_limit());
        self.pacer.wait();
        match self.program.frame(window) {
            Ok(true) => {}
            Ok(false) => el.exit(),
            Err(e) => self.fail(el, e),
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.program.stop();
        self.window = None;
    }
}

/// Opens a window and runs `program` in it until it says stop or the window is closed.
pub fn run_program(title: &str, size: (u32, u32), program: &mut dyn Program) -> Result<(), Errors> {
    let win = |what: &str, e: String| EngineError::new(error::WINDOW_FAILED, what, e, "event loop running");
    let event_loop = EventLoop::new().map_err(|e| win("EventLoop::new", e.to_string()))?;
    let pacer = Pacer::new(TARGET_FPS, Instant::now());
    let mut host = Host { program, title, size, window: None, pacer, error: None };
    event_loop.run_app(&mut host).map_err(|e| win("run_app", e.to_string()))?;
    host.error.map_or(Ok(()), Err)
}
