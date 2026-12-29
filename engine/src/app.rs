//! What the `angine` commands run: the benchmark (window or headless) and the headless sample scene.

use std::path::PathBuf;
use std::time::Instant;

use glam::Vec3;
use serde::Serialize;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use crate::core::error::{self, AngineError};
use crate::core::measure::{self, Scope, Scopes};
use crate::core::pacing::{Pacer, TARGET_FPS};
use crate::render::scene::{SampleScene, StressScene};
use crate::render::{Camera, DrawList, FrameStats, GpuMemory, Outcome, RenderConfig, Renderer, validation_messages};

/// Output size of headless runs, and the window size asked for.
const OUTPUT_SIZE: (u32, u32) = (1280, 720);
const ALLOC_SCOPE: &str = "rust heap allocations on the main thread inside the frame; driver/C allocations not counted";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BenchScene {
    Empty,
    Stress { triangles: u32, draws: u32 },
}

pub struct BenchOptions {
    pub frames: u32,
    pub warmup: u32,
    pub scene: BenchScene,
    /// No window; always 1280x720.
    pub headless: bool,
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
    pub forward: MeanP99Max,
    pub post: MeanP99Max,
}

#[derive(Serialize)]
pub struct BenchReport {
    pub scene: &'static str,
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
            format!("gpu ms:        {}", gpu(self.gpu_ms.as_ref())),
            format!("  forward:     {}", gpu(passes.map(|p| &p.forward))),
            format!("  post:        {}", gpu(passes.map(|p| &p.post))),
            format!(
                "draw:          {} calls, {} instances, {} triangles, {} culled, {} rejected",
                d.draw_calls, d.instances, d.triangles, d.culled, d.rejected
            ),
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

/// A renderer with its scene and the samples taken so far.
struct Bench {
    renderer: Renderer,
    camera: Camera,
    draws: DrawList,
    pacer: Pacer,
    scopes: Scopes,
    warmup_left: u32,
    last_start: Option<Instant>,
    /// Preallocated so that recording a sample never allocates.
    frame_ms: Vec<f64>,
    cpu_ms: Vec<f64>,
    blocked_ms: Vec<f64>,
    gpu_ms: [Vec<f64>; 3],
    allocs: Vec<u64>,
}

impl Bench {
    fn new(opts: &BenchOptions, window: Option<&Window>) -> Result<Self, AngineError> {
        let mut config = RenderConfig::default();
        if let BenchScene::Stress { triangles, draws } = opts.scene {
            // Room for whatever was asked. The worst case is one triangle per draw: 4 vertices, 3 indices.
            config.max_materials = config.max_materials.max(draws as usize);
            config.max_instances = config.max_instances.max(draws as usize);
            config.max_vertices = config.max_vertices.max(triangles.saturating_mul(2));
            config.max_indices = config.max_indices.max(triangles.saturating_mul(6));
        }
        let mut renderer = match window {
            Some(w) => Renderer::new(w, &config)?,
            None => Renderer::headless(OUTPUT_SIZE, &config)?,
        };
        let (camera, draws) = match opts.scene {
            BenchScene::Empty => {
                let eye = Vec3::new(0.0, 0.0, 3.0);
                let camera = Camera::perspective(eye, Vec3::ZERO, Vec3::Y, 1.0, renderer.aspect(), 0.1, 100.0);
                (camera, DrawList::with_capacity(0))
            }
            BenchScene::Stress { triangles, draws } => {
                let s = StressScene::build(&mut renderer, triangles, draws)?;
                (s.camera, s.draws)
            }
        };
        let samples = || Vec::with_capacity(opts.frames as usize);
        Ok(Self {
            renderer,
            camera,
            draws,
            pacer: Pacer::new(TARGET_FPS, Instant::now()),
            scopes: Scopes::default(),
            warmup_left: opts.warmup,
            last_start: None,
            frame_ms: samples(),
            cpu_ms: samples(),
            blocked_ms: samples(),
            gpu_ms: [samples(), samples(), samples()],
            allocs: Vec::with_capacity(opts.frames as usize),
        })
    }

    fn frame(&mut self, size: (u32, u32)) -> Result<(), AngineError> {
        self.pacer.wait();

        // Frame section: from here until present returns.
        let start = Instant::now();
        measure::section_begin();
        let t = self.scopes.begin();
        let result = self.renderer.draw(size, &self.camera, &self.draws, &mut self.scopes);
        self.scopes.end(Scope::Frame, t);
        let allocs = measure::section_end();

        if result? == Outcome::Skipped {
            self.last_start = None;
            return Ok(());
        }
        let interval = self.last_start.replace(start).map(|p| start.duration_since(p).as_secs_f64() * 1e3);
        let gpu = self.renderer.take_gpu_times();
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
        self.allocs.push(allocs);
        if let Some(g) = gpu {
            for (samples, ms) in self.gpu_ms.iter_mut().zip([g.total_ms, g.forward_ms, g.post_ms]) {
                samples.push(ms);
            }
        }
        Ok(())
    }

    fn done(&self, opts: &BenchOptions) -> bool {
        self.frame_ms.len() as u32 >= opts.frames
    }

    fn report(&self, opts: &BenchOptions, monitor_refresh_hz: Option<f64>) -> BenchReport {
        let r = &self.renderer;
        let work: Vec<f64> = self.cpu_ms.iter().zip(&self.blocked_ms).map(|(c, b)| c - b).collect();
        let [total, forward, post] = self.gpu_ms.each_ref().map(|v| MeanP99Max::of(v));
        let has_gpu = !self.gpu_ms[0].is_empty();
        let frame_ms = MeanP99Max::of(&self.frame_ms);
        BenchReport {
            scene: match opts.scene {
                BenchScene::Empty => "empty",
                BenchScene::Stress { .. } => "stress",
            },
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
            gpu_ms: has_gpu.then_some(total),
            gpu_pass_ms: has_gpu.then_some(GpuPasses { forward, post }),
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

struct App {
    opts: BenchOptions,
    // Declared before `window`: the renderer must drop first.
    bench: Option<Bench>,
    window: Option<Window>,
    result: Option<Result<BenchReport, AngineError>>,
}

impl App {
    fn finish(&mut self, el: &ActiveEventLoop, result: Result<BenchReport, AngineError>) {
        self.result = Some(result);
        el.exit();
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
        let size = PhysicalSize::new(OUTPUT_SIZE.0, OUTPUT_SIZE.1);
        let window = match el.create_window(Window::default_attributes().with_title("angine").with_inner_size(size)) {
            Ok(w) => self.window.insert(w),
            Err(e) => {
                let e = AngineError::new(error::WINDOW_FAILED, "create_window", e.to_string(), "window created");
                return self.finish(el, Err(e));
            }
        };
        match Bench::new(&self.opts, Some(window)) {
            Ok(b) => self.bench = Some(b),
            Err(e) => self.finish(el, Err(e)),
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) => {
                if let Some(b) = &mut self.bench {
                    b.renderer.mark_resized();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let (Some(window), Some(bench), None) = (&self.window, &mut self.bench, &self.result) else {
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
        if let Err(e) = bench.frame((size.width, size.height)) {
            return self.finish(el, Err(e));
        }
        if bench.done(&self.opts) {
            // Asked now, not at window creation: Wayland does not know the monitor that early.
            let report = bench.report(&self.opts, refresh_hz(window));
            self.finish(el, Ok(report));
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.bench = None;
        self.window = None;
    }
}

/// Renders `warmup + frames` frames paced to 60 FPS and reports.
pub fn run_bench(opts: BenchOptions) -> Result<BenchReport, AngineError> {
    if opts.headless {
        let mut bench = Bench::new(&opts, None)?;
        while !bench.done(&opts) {
            bench.frame(OUTPUT_SIZE)?;
        }
        return Ok(bench.report(&opts, None));
    }
    let win = |what: &str, e: String| AngineError::new(error::WINDOW_FAILED, what, e, "event loop running");
    let event_loop = EventLoop::new().map_err(|e| win("EventLoop::new", e.to_string()))?;
    let frames = opts.frames;
    let mut app = App { opts, bench: None, window: None, result: None };
    event_loop.run_app(&mut app).map_err(|e| win("run_app", e.to_string()))?;
    app.result.unwrap_or_else(|| {
        let limit = format!("{frames} frames");
        Err(AngineError::new(error::BENCH_INCOMPLETE, "window closed", "fewer frames", limit))
    })
}

pub struct RunOptions {
    pub frames: u32,
    pub screenshot: Option<PathBuf>,
    /// Frame to capture, 1 to `frames`.
    pub at: u32,
}

/// Holds no timings: two runs with the same options give the same report on the same machine.
#[derive(Serialize)]
pub struct RunReport {
    pub scene: &'static str,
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

/// Renders the sample scene without a window, as fast as possible.
pub fn run_headless(opts: RunOptions) -> Result<RunReport, AngineError> {
    let mut r = Renderer::headless(OUTPUT_SIZE, &RenderConfig::default())?;
    let scene = SampleScene::build(&mut r)?;
    let mut draws = DrawList::with_capacity(SampleScene::MAX_DRAWS);
    let mut scopes = Scopes::default();
    let (mut per_frame_max, mut total) = (0, 0);
    let mut screenshot = None;
    for frame in 1..=opts.frames {
        measure::section_begin();
        let drawn =
            scene.populate(frame, &mut draws).and_then(|()| r.draw(OUTPUT_SIZE, &scene.camera, &draws, &mut scopes));
        let allocs = measure::section_end();
        drawn?;
        per_frame_max = allocs.max(per_frame_max);
        total += allocs;
        if let Some(path) = opts.screenshot.as_ref().filter(|_| frame == opts.at) {
            r.save_png(path)?;
            screenshot = Some(Screenshot { path: path.clone(), frame });
        }
    }
    Ok(RunReport {
        scene: "sample",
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
