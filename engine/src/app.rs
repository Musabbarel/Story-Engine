//! Window loop and the empty-window benchmark.

use std::time::Instant;

use serde::Serialize;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use crate::core::error::{self, AngineError};
use crate::core::measure::{self, Scope, Scopes};
use crate::core::pacing::{Pacer, TARGET_FPS};
use crate::render::{Outcome, Renderer};

pub struct BenchOptions {
    pub frames: u32,
    pub warmup: u32,
}

#[derive(Serialize)]
pub struct MeanP99Max {
    pub mean: f64,
    pub p99: f64,
    pub max: f64,
}

#[derive(Serialize)]
pub struct MeanMax {
    pub mean: f64,
    pub max: f64,
}

#[derive(Serialize)]
pub struct Allocs {
    pub per_frame_max: u64,
    pub total: u64,
    pub scope: &'static str,
}

#[derive(Serialize)]
pub struct BenchReport {
    pub device: String,
    pub resolution: [u32; 2],
    pub present_mode: String,
    pub monitor_refresh_hz: Option<f64>,
    pub validation: &'static str,
    pub build: &'static str,
    pub target_fps: u32,
    pub warmup_frames: u32,
    pub frames: u32,
    pub frame_ms: MeanP99Max,
    pub fps: f64,
    /// Whole frame section: fence wait + acquire + record + submit + present.
    pub cpu_ms: MeanMax,
    /// Part of cpu_ms spent blocked in fence wait and image acquire.
    pub cpu_blocked_ms: f64,
    /// None when the queue does not support timestamps.
    pub gpu_ms: Option<MeanMax>,
    pub allocs: Allocs,
}

impl BenchReport {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("report serializes")
    }

    pub fn to_text(&self) -> String {
        let gpu =
            self.gpu_ms.as_ref().map_or("unsupported".into(), |g| format!("mean {:.3}  max {:.3}", g.mean, g.max));
        let hz = self.monitor_refresh_hz.map_or("unknown".into(), |h| format!("{h:.2} Hz"));
        format!(
            "device:        {}\nresolution:    {}x{}\npresent mode:  {}\nmonitor:       {}\nbuild:         {}   validation: {}\n\
             frames:        {} measured after {} warm-up (target {} FPS)\n\
             frame ms:      mean {:.3}  p99 {:.3}  max {:.3}\nfps:           {:.2}\n\
             cpu ms:        mean {:.3}  max {:.3}  (blocked in wait/acquire: {:.3})\ngpu ms:        {}\n\
             allocs/frame:  max {}  total {}  ({})\n",
            self.device,
            self.resolution[0],
            self.resolution[1],
            self.present_mode,
            hz,
            self.build,
            self.validation,
            self.frames,
            self.warmup_frames,
            self.target_fps,
            self.frame_ms.mean,
            self.frame_ms.p99,
            self.frame_ms.max,
            self.fps,
            self.cpu_ms.mean,
            self.cpu_ms.max,
            self.cpu_blocked_ms,
            gpu,
            self.allocs.per_frame_max,
            self.allocs.total,
            self.allocs.scope,
        )
    }
}

struct App {
    opts: BenchOptions,
    // Declared before `window`: the renderer must drop first.
    renderer: Option<Renderer>,
    window: Option<Window>,
    pacer: Option<Pacer>,
    scopes: Scopes,
    presented: u32,
    last_start: Option<Instant>,
    frame_ms: Vec<f64>,
    cpu_ms: Vec<f64>,
    blocked_ms: Vec<f64>,
    gpu_ms: Vec<f64>,
    allocs: Vec<u64>,
    refresh_hz: Option<f64>,
    info: Option<(String, [u32; 2], String, &'static str)>,
    error: Option<AngineError>,
}

impl App {
    fn fail(&mut self, el: &ActiveEventLoop, e: AngineError) {
        self.error = Some(e);
        el.exit();
    }

    fn frame(&mut self, el: &ActiveEventLoop) {
        let (Some(window), Some(renderer), Some(pacer)) = (&self.window, &mut self.renderer, &mut self.pacer) else {
            return;
        };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            // Minimized: sleep until the next window event instead of spinning.
            el.set_control_flow(ControlFlow::Wait);
            self.last_start = None;
            return;
        }
        el.set_control_flow(ControlFlow::Poll);
        pacer.wait();

        // Frame section: after winit dispatch, until present returns.
        let start = Instant::now();
        measure::section_begin();
        let t = self.scopes.begin();
        let result = renderer.render_frame((size.width, size.height), &mut self.scopes);
        self.scopes.end(Scope::Frame, t);
        let allocs = measure::section_end();

        match result {
            Err(e) => return self.fail(el, e),
            Ok(Outcome::Skipped) => {
                self.last_start = None;
                return;
            }
            Ok(Outcome::Presented) => {}
        }
        let interval = self.last_start.replace(start).map(|p| start.duration_since(p).as_secs_f64() * 1e3);
        let gpu = renderer.gpu_ns.take();
        self.presented += 1;
        if self.presented <= self.opts.warmup {
            return;
        }
        let Some(interval) = interval else { return };
        let s = &self.scopes;
        self.frame_ms.push(interval);
        self.cpu_ms.push(s.last_ms(Scope::Frame));
        self.blocked_ms.push(s.last_ms(Scope::FenceWait) + s.last_ms(Scope::Acquire));
        self.allocs.push(allocs);
        if let Some(g) = gpu {
            self.gpu_ms.push(g / 1e6);
        }
        if self.frame_ms.len() as u32 >= self.opts.frames {
            let (w, h) = renderer.extent();
            // The monitor is often unknown at window creation on Wayland; ask again now.
            self.refresh_hz = window
                .current_monitor()
                .and_then(|m| m.refresh_rate_millihertz())
                .map(|m| f64::from(m) / 1000.0)
                .or(self.refresh_hz);
            self.info = Some((renderer.device_name.clone(), [w, h], renderer.present_mode(), renderer.validation));
            el.exit();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("angine").with_inner_size(LogicalSize::new(1280.0, 720.0));
        let window = match el.create_window(attrs) {
            Ok(w) => w,
            Err(e) => {
                return self.fail(
                    el,
                    AngineError::new(error::WINDOW_FAILED, "create_window", e.to_string(), "window created"),
                );
            }
        };
        self.refresh_hz =
            window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).map(|mhz| f64::from(mhz) / 1000.0);
        match Renderer::new(&window) {
            Ok(r) => self.renderer = Some(r),
            Err(e) => {
                self.window = Some(window);
                return self.fail(el, e);
            }
        }
        self.window = Some(window);
        self.pacer = Some(Pacer::new(TARGET_FPS, Instant::now()));
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) => {
                if let Some(r) = &mut self.renderer {
                    r.mark_resized();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.frame(el);
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.renderer = None;
        self.window = None;
    }
}

/// Opens the empty window, renders `warmup + frames` frames and reports.
pub fn run_bench(opts: BenchOptions) -> Result<BenchReport, AngineError> {
    let n = opts.frames as usize;
    let win = |what: &str, e: String| AngineError::new(error::WINDOW_FAILED, what, e, "event loop running");
    let event_loop = EventLoop::new().map_err(|e| win("EventLoop::new", e.to_string()))?;
    let mut app = App {
        opts,
        renderer: None,
        window: None,
        pacer: None,
        scopes: Scopes::default(),
        presented: 0,
        last_start: None,
        // Preallocated so recording samples never allocates.
        frame_ms: Vec::with_capacity(n + 1),
        cpu_ms: Vec::with_capacity(n + 1),
        blocked_ms: Vec::with_capacity(n + 1),
        gpu_ms: Vec::with_capacity(n + 1),
        allocs: Vec::with_capacity(n + 1),
        refresh_hz: None,
        info: None,
        error: None,
    };
    event_loop.run_app(&mut app).map_err(|e| win("run_app", e.to_string()))?;
    if let Some(e) = app.error {
        return Err(e);
    }
    let Some((device, resolution, present_mode, validation)) = app.info else {
        return Err(AngineError::new(
            error::BENCH_INCOMPLETE,
            "window closed",
            format!("{} of {} frames", app.frame_ms.len(), n),
            format!("{n} frames"),
        ));
    };
    let mean_max = |v: &[f64]| MeanMax { mean: measure::mean(v), max: measure::max(v) };
    let frame_mean = measure::mean(&app.frame_ms);
    Ok(BenchReport {
        device,
        resolution,
        present_mode,
        monitor_refresh_hz: app.refresh_hz,
        validation,
        build: if cfg!(debug_assertions) { "dev" } else { "release" },
        target_fps: TARGET_FPS,
        warmup_frames: app.opts.warmup,
        frames: app.opts.frames,
        frame_ms: MeanP99Max {
            mean: frame_mean,
            p99: measure::percentile(&app.frame_ms, 99.0),
            max: measure::max(&app.frame_ms),
        },
        fps: 1000.0 / frame_mean,
        cpu_ms: mean_max(&app.cpu_ms),
        cpu_blocked_ms: measure::mean(&app.blocked_ms),
        gpu_ms: (!app.gpu_ms.is_empty()).then(|| mean_max(&app.gpu_ms)),
        allocs: Allocs {
            per_frame_max: app.allocs.iter().copied().max().unwrap_or(0),
            total: app.allocs.iter().sum(),
            scope: "rust heap allocations on the main thread inside render_frame; driver/C allocations not counted",
        },
    })
}
