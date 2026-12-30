//! `test-dunyasi`: the test world in a window, or replayed from recorded input without one.
//! Run: cargo run --release -p angine-game

mod view;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use angine_engine::app::{Program, run_program};
use angine_engine::audio::{Audio, Bus};
use angine_engine::core::error::{self, AngineError};
use angine_engine::core::input::{
    ActionMap, GamepadPoller, InputConfig, InputSampler, RawEvent, Recorder, Replayer, StepInput, winit_edge,
};
use angine_engine::core::measure::{self, CountingAlloc, Scope};
use angine_engine::core::pacing::{Pacer, TARGET_FPS};
use angine_engine::core::step::FixedStep;
use angine_engine::render::{GpuTimes, Renderer, validation_messages};
use angine_engine::save::{SaveStore, Settings, data_dir};
use angine_engine::story::Space;
use angine_engine::ui::{Item, MenuActions, MenuInput, MenuState};
use angine_game::{Game, Place, SoundBank};
use angine_pack::{Package, bake};
use glam::Vec3;
use winit::event::{DeviceEvent, ElementState, WindowEvent};
use winit::window::{CursorGrabMode, Fullscreen, Window};

use view::View;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const TITLE: &str = "Angine test dünyası";
const GAME_ID: &str = "angine-test-world";
/// Half an hour of recorded steps.
const RECORD_STEPS: usize = 60 * 60 * 30;
const USAGE: &str = "test-dunyasi [--record FILE] | --headless --frames N [--input FILE] [--size WxH] \
                     [--screenshot PNG [--at FRAME]] [--record FILE] [--bench]";

#[derive(Default)]
struct Options {
    headless: bool,
    bench: bool,
    frames: u32,
    at: Option<u32>,
    size: Option<(u32, u32)>,
    input: Option<PathBuf>,
    record: Option<PathBuf>,
    screenshot: Option<PathBuf>,
}

fn bad(what: &str, got: impl Into<String>) -> AngineError {
    AngineError::new(error::BAD_VALUE, what, got.into(), USAGE)
}

fn options(mut args: impl Iterator<Item = String>) -> Result<Options, AngineError> {
    let mut o = Options::default();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or_else(|| AngineError::new(error::MISSING_VALUE, &a, "no value", USAGE));
        let number = |v: String| v.parse::<u32>().ok().filter(|&n| n > 0).ok_or_else(|| bad(&a, v));
        match a.as_str() {
            "--headless" => o.headless = true,
            "--bench" => o.bench = true,
            "--frames" => o.frames = number(value()?)?,
            "--at" => o.at = Some(number(value()?)?),
            "--size" => {
                let v = value()?;
                let parts = v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                o.size = Some(parts.filter(|&(w, h)| w > 0 && h > 0).ok_or_else(|| bad(&a, v))?);
            }
            "--input" => o.input = Some(value()?.into()),
            "--record" => o.record = Some(value()?.into()),
            "--screenshot" => o.screenshot = Some(value()?.into()),
            _ => return Err(AngineError::new(error::UNKNOWN_ARGUMENT, "argument", format!("`{a}`"), USAGE)),
        }
    }
    let only_headless = o.bench || o.frames > 0 || o.at.is_some() || o.input.is_some() || o.screenshot.is_some();
    if only_headless && !o.headless {
        return Err(bad("--headless", "absent"));
    }
    if o.headless && o.frames == 0 {
        return Err(bad("--frames", "absent"));
    }
    Ok(o)
}

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

/// Packs the three models where the renderer can load them; the level with baked sky light. The
/// level of the run before is the bake cache.
fn packages() -> Result<(Package, [PathBuf; 7]), Vec<AngineError>> {
    let dir = repo("../target/test-dunyasi");
    std::fs::create_dir_all(&dir).map_err(|e| {
        vec![AngineError::new(error::PACKAGE_WRITE, dir.display().to_string(), e.to_string(), "a folder")]
    })?;
    let paths = ["world", "person", "hands", "car", "boat", "road", "pool"].map(|n| dir.join(format!("{n}.pak")));
    let settings = bake::Settings { sky: Vec3::new(0.5, 0.58, 0.75), samples: 8, ..bake::Settings::preview() };
    let old = Package::load(&paths[0]).ok();
    let mut level = None;
    for (name, path) in ["test_world", "person", "hands", "car", "boat", "road", "pool"].iter().zip(&paths) {
        let glb = repo(&format!("assets/{name}.glb"));
        let (package, report) =
            if level.is_none() { bake::build(&glb, settings, old.as_ref()) } else { angine_pack::build(&glb, true) };
        let package = package.filter(|_| report.ok()).ok_or(report.errors)?;
        package.save(path).map_err(|e| vec![e])?;
        level.get_or_insert(package);
    }
    Ok((level.expect("all were packed"), paths))
}

/// The game, its pause menu and what was recorded: the same in the window and without one.
struct Session {
    game: Game,
    paused: bool,
    quit: bool,
    sampler: InputSampler,
    menu_sampler: InputSampler,
    menu_map: ActionMap,
    menu: MenuState,
    actions: MenuActions,
    settings: Settings,
    store: Option<SaveStore<()>>,
    record: Option<(Recorder, PathBuf)>,
    /// What the pause menu shows as the place; gone to when the menu closes.
    place: usize,
}

impl Session {
    fn new(game: Game, record: Option<PathBuf>, store: Option<SaveStore<()>>) -> Result<Session, AngineError> {
        let map = game.action_map().clone();
        // The menu's keys, plus what closes it again.
        let menu_text = include_str!("../../engine/src/ui/menu.ron").replacen(
            "actions: {",
            "actions: { \"pause\": [Key(Escape), Pad(Start)],",
            1,
        );
        let menu_map = ActionMap::from_ron_str(&menu_text, "menu.ron")?;
        let actions = MenuActions::bind(&menu_map).ok_or_else(|| bad("menu.ron", "an action is missing"))?;
        let settings = store.as_ref().map_or_else(
            || Settings::new(InputConfig::default()),
            |s| {
                let (settings, problems) = s.load_settings(&InputConfig::default());
                problems.iter().for_each(|p| eprintln!("{p}"));
                settings
            },
        );
        let mut session = Session {
            sampler: InputSampler::new(map),
            menu_sampler: InputSampler::new(menu_map.clone()),
            menu_map,
            menu: MenuState::default(),
            actions,
            settings,
            store,
            record: record.map(|path| (Recorder::new(RECORD_STEPS), path)),
            game,
            paused: false,
            quit: false,
            place: 0,
        };
        session.apply_settings();
        Ok(session)
    }

    fn pause(&mut self, paused: bool) {
        if paused != self.paused {
            self.paused = paused;
            self.menu.focus = 0;
            if paused {
                self.place = self.game.place() as usize;
            }
            // Forget what was held: it was meant for the other screen.
            self.sampler.set_map(self.game.action_map().clone());
            self.apply_settings();
            self.menu_sampler.set_map(self.menu_map.clone());
            if !paused
                && let Some(store) = &self.store
                && let Err(e) = store.save_settings(&self.settings)
            {
                eprintln!("{e}");
            }
            if !paused && self.place != self.game.place() as usize {
                self.act(Place::ACTIONS[self.place]);
            }
        }
    }

    /// An action of the menu, as a step with its key, so a recording of this session replays the same.
    fn act(&mut self, action: &str) {
        if let Some(i) = self.game.action_map().action_names().iter().position(|a| a == action) {
            let bit = 1 << i;
            self.step(StepInput { held: bit, pressed: bit, ..StepInput::default() });
        }
    }

    /// The settings the game and its input hold a copy of.
    fn apply_settings(&mut self) {
        if let Some(crouch) = self.sampler.map().action("crouch") {
            self.sampler.set_toggle(crouch, self.settings.crouch_toggle);
        }
        self.game.camera_dip = self.settings.camera_dip;
    }

    /// One 60 Hz step of the game, which is not paused.
    fn step(&mut self, input: StepInput) {
        if let Some((recorder, _)) = &mut self.record {
            recorder.record(input);
        }
        if self.game.action_map().action("pause").is_some_and(|a| input.pressed(a)) {
            self.pause(true);
        } else {
            let fresh = ["reset", "load", "place_yard", "place_road", "place_lake"];
            if fresh.iter().any(|n| self.game.action_map().action(n).is_some_and(|a| input.pressed(a))) {
                self.sampler.release_toggles();
            }
            self.game.step(&input);
        }
    }

    /// Draws the pause menu into the game's UI and acts on it.
    fn menu(&mut self, cursor: [f32; 2]) {
        let step = self.menu_sampler.sample();
        if self.menu_map.action("pause").is_some_and(|a| step.pressed(a)) {
            return self.pause(false);
        }
        let story = &self.game.world().story;
        let mut text = [const { String::new() }; 16];
        let keys = [
            "title",
            "continue",
            "reset",
            "volume",
            "sensitivity",
            "invert",
            "dither",
            "fullscreen",
            "quit",
            "frame_limit",
            "crouch_toggle",
            "camera_dip",
            "place",
        ]
        .map(|k| ("menu", k));
        let places = ["yard", "road", "lake"].map(|k| ("place", k));
        for (slot, (table, key)) in text.iter_mut().zip(keys.into_iter().chain(places)) {
            let id = story.id(Space::Line, &format!("{table}.{key}"));
            *slot = id.map_or("?", |id| story.text(id)).to_owned();
        }
        let s = &mut self.settings;
        let mut volume = s.volumes.master.min(1.0);
        let mut sensitivity = (s.mouse_sensitivity - 0.2) / 2.8;
        let mut limit = usize::from(s.frame_cap == 30);
        let places = [text[13].as_str(), &text[14], &text[15]];
        let mut items = [
            (text[1].as_str(), Item::Button),
            (&text[2], Item::Button),
            (&text[12], Item::Choice(&mut self.place, &places)),
            (&text[3], Item::Slider(&mut volume)),
            (&text[4], Item::Slider(&mut sensitivity)),
            (&text[5], Item::Toggle(&mut s.invert_y)),
            (&text[6], Item::Toggle(&mut s.dither)),
            (&text[7], Item::Toggle(&mut s.fullscreen)),
            (&text[9], Item::Choice(&mut limit, &["60 FPS", "30 FPS"])),
            (&text[10], Item::Toggle(&mut s.crouch_toggle)),
            (&text[11], Item::Toggle(&mut s.camera_dip)),
            (&text[8], Item::Button),
        ];
        let ui = self.game.ui_mut();
        ui.clear();
        let chosen = ui.menu(&text[0], &mut items, &mut self.menu, &self.actions, MenuInput { step, cursor });
        s.frame_cap = if limit == 1 { 30 } else { 60 };
        s.volumes.master = volume;
        s.mouse_sensitivity = 0.2 + sensitivity * 2.8;
        match chosen {
            Some(0) => self.pause(false),
            Some(1) => {
                self.pause(false);
                self.act("reset");
            }
            Some(11) => self.quit = true,
            _ => {}
        }
    }

    fn save_record(&self) -> Result<(), AngineError> {
        match &self.record {
            Some((recorder, path)) => recorder.save(path, self.game.action_map()),
            None => Ok(()),
        }
    }
}

fn load_game() -> Result<(Game, [PathBuf; 7]), Vec<AngineError>> {
    let (level, paths) = packages()?;
    let game = Game::load_level(repo("assets"), repo("data"), Some(level))?;
    Ok((game, paths))
}

struct Running {
    view: View,
    step: FixedStep,
    last: Instant,
    audio: Audio,
    bank: SoundBank,
    gamepad: Option<GamepadPoller>,
    captured: bool,
    cursor: [f32; 2],
    fps: f32,
    fullscreen: bool,
}

struct Play {
    session: Session,
    paths: [PathBuf; 7],
    running: Option<Running>,
}

fn capture(window: &Window, on: bool) -> bool {
    if on {
        // Wayland locks, X11 and Windows confine.
        let grabbed = window
            .set_cursor_grab(CursorGrabMode::Locked)
            .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
        window.set_cursor_visible(grabbed.is_err());
        grabbed.is_ok()
    } else {
        // Nothing to do about a window system that refuses to let go.
        let _ = window.set_cursor_grab(CursorGrabMode::None);
        window.set_cursor_visible(true);
        false
    }
}

impl Program for Play {
    fn start(&mut self, window: &Window) -> Result<(), AngineError> {
        let renderer = Renderer::new(window, &view::config())?;
        let paths = self.paths.each_ref().map(PathBuf::as_path);
        let view = View::new(renderer, paths)?;
        let audio = Audio::open();
        if let Some(note) = &audio.output().note {
            eprintln!("{note}");
        }
        let bank = SoundBank::new(&audio);
        let gamepad = GamepadPoller::new().map_err(|e| eprintln!("{e}")).ok();
        self.running = Some(Running {
            view,
            step: FixedStep::new(),
            last: Instant::now(),
            audio,
            bank,
            gamepad,
            captured: capture(window, true),
            cursor: [0.0; 2],
            fps: TARGET_FPS as f32,
            fullscreen: false,
        });
        Ok(())
    }

    fn window_event(&mut self, window: &Window, event: &WindowEvent) {
        let Some(r) = &mut self.running else { return };
        let session = &mut self.session;
        match event {
            WindowEvent::Resized(_) => r.view.renderer.mark_resized(),
            WindowEvent::Focused(false) => {
                session.pause(true);
                r.captured = capture(window, false);
            }
            WindowEvent::CursorMoved { position, .. } => r.cursor = [position.x as f32, position.y as f32],
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } if !session.paused && !r.captured => {
                r.captured = capture(window, true);
                return;
            }
            _ => {}
        }
        if let Some(raw) = winit_edge::from_window_event(event) {
            let sampler = if session.paused { &mut session.menu_sampler } else { &mut session.sampler };
            sampler.apply(raw);
        }
    }

    fn device_event(&mut self, event: &DeviceEvent) {
        let Some(r) = &self.running else { return };
        if !r.captured || self.session.paused {
            return;
        }
        if let Some(RawEvent::MouseMotion { dx, dy }) = winit_edge::from_device_event(event) {
            let s = &self.session.settings;
            let turn = |v: f32, invert: bool| v * s.mouse_sensitivity * if invert { -1.0 } else { 1.0 };
            let raw = RawEvent::MouseMotion { dx: turn(dx, s.invert_x), dy: turn(dy, s.invert_y) };
            self.session.sampler.apply(raw);
        }
    }

    fn frame(&mut self, window: &Window) -> Result<bool, AngineError> {
        let Some(r) = &mut self.running else { return Ok(true) };
        let session = &mut self.session;
        if let Some(pad) = &mut r.gamepad {
            pad.poll(if session.paused { &mut session.menu_sampler } else { &mut session.sampler });
        }
        let now = Instant::now();
        let elapsed = now - std::mem::replace(&mut r.last, now);
        r.fps += (1.0 / elapsed.as_secs_f32().max(1e-3) - r.fps) * 0.05;
        let plan = r.step.advance(elapsed);
        if r.view.ready() {
            for _ in 0..plan.steps {
                if !session.paused {
                    let input = session.sampler.sample();
                    session.step(input);
                }
            }
        }
        if session.paused && r.captured {
            r.captured = capture(window, false);
        }
        let s = &session.settings;
        r.view.renderer.post.dither = f32::from(u8::from(s.dither));
        // A full queue drops the change until the next frame.
        let _ = r.audio.set_bus_volume(Bus::Master, s.volumes.master);
        if s.fullscreen != r.fullscreen {
            r.fullscreen = s.fullscreen;
            window.set_fullscreen(r.fullscreen.then_some(Fullscreen::Borderless(None)));
        }
        let size = window.inner_size();
        let was_paused = session.paused;
        let alpha = if session.paused { 1.0 } else { plan.alpha };
        let cursor = r.cursor;
        let fps = r.fps.round() as u32;
        let size = (size.width, size.height);
        r.view.draw(session, size, alpha, fps, cursor)?;
        if was_paused && !session.paused {
            r.captured = capture(window, true);
        }
        session.game.sounds(&mut r.audio, &r.bank);
        Ok(!session.quit)
    }

    fn frame_limit(&self) -> u32 {
        // Whole divisors of 60 Hz only: 50 or 45 would judder.
        if self.session.settings.frame_cap == 30 { 30 } else { TARGET_FPS }
    }

    fn stop(&mut self) {
        self.running = None;
    }
}

fn play(options: Options) -> Result<(), Vec<AngineError>> {
    let one = |e: AngineError| vec![e];
    let (mut game, paths) = load_game()?;
    let dir = data_dir(GAME_ID).map_err(one)?;
    game.set_save_dir(&dir).map_err(one)?;
    let store = SaveStore::open_in(&dir, env!("CARGO_PKG_VERSION")).map_err(one)?;
    let session = Session::new(game, options.record, Some(store)).map_err(one)?;
    let mut program = Play { session, paths, running: None };
    run_program(TITLE, (1280, 720), &mut program).map_err(one)?;
    program.session.save_record().map_err(one)
}

#[derive(serde::Serialize)]
struct MeanP99Max {
    mean: f64,
    p99: f64,
    max: f64,
}

impl MeanP99Max {
    fn of(v: &[f64]) -> Self {
        Self { mean: measure::mean(v), p99: measure::percentile(v, 99.0), max: measure::max(v) }
    }
}

fn headless(o: Options) -> Result<(), Vec<AngineError>> {
    let one = |e: AngineError| vec![e];
    let start = Instant::now();
    let (mut game, paths) = load_game()?;
    // Never the player's own saves.
    let saves = std::env::temp_dir().join(format!("test-dunyasi-{}", std::process::id()));
    game.set_save_dir(&saves).map_err(one)?;
    let mut session = Session::new(game, o.record, None).map_err(one)?;
    let mut replay = match &o.input {
        Some(path) => Some(Replayer::load(path, session.game.action_map()).map_err(one)?),
        None => None,
    };
    let size = o.size.unwrap_or((1280, 720));
    let renderer = Renderer::headless(size, &view::config()).map_err(one)?;
    let mut view = View::new(renderer, paths.each_ref().map(PathBuf::as_path)).map_err(one)?;
    while !view.ready() {
        view.draw(&mut session, size, 1.0, 0, [0.0; 2]).map_err(one)?;
    }
    let load_ms = start.elapsed().as_secs_f64() * 1e3;
    let mut bank_audio = Audio::offline(48_000);
    let bank = SoundBank::new(&bank_audio);
    let mut mixed = vec![0.0; 1600];

    let frames = o.frames as usize;
    let mut pacer = Pacer::new(TARGET_FPS, Instant::now());
    let [mut frame, mut work, mut steps] = [(); 3].map(|()| Vec::with_capacity(frames));
    let mut gpu = Vec::with_capacity(frames);
    let (mut per_frame_max, mut total) = (0, 0);
    let mut last: Option<Instant> = None;
    for n in 1..=o.frames {
        if o.bench {
            pacer.wait();
        }
        let started = Instant::now();
        measure::section_begin();
        let input = replay.as_mut().and_then(Replayer::next_step);
        // Steps in the menu are not recorded, so a next one means that the menu was closed.
        let resumed = session.paused && input.is_some();
        if resumed {
            session.pause(false);
        }
        let place = session.game.place();
        if !session.paused {
            // A replay that has ended holds nothing down.
            session.step(input.unwrap_or_default());
        }
        let stepped = started.elapsed();
        view.draw(&mut session, size, 1.0, TARGET_FPS, [0.0; 2]).map_err(one)?;
        session.game.sounds(&mut bank_audio, &bank);
        let allocs = measure::section_end();
        // Opening, drawing and closing the menu allocate; the measure is of the game.
        // So does building the place gone to.
        if !session.paused && !resumed && session.game.place() == place {
            per_frame_max = allocs.max(per_frame_max);
            total += allocs;
        }
        // The offline mixer drains its command queue only when asked to.
        let _ = bank_audio.render_into(&mut mixed);
        if let Some(t) = view.renderer.take_gpu_times() {
            gpu.push(t);
        }
        if let Some(p) = last.replace(started) {
            frame.push(started.duration_since(p).as_secs_f64() * 1e3);
        }
        let s = view.scopes();
        let blocked = s.last_ms(Scope::FenceWait) + s.last_ms(Scope::Acquire);
        work.push(started.elapsed().as_secs_f64() * 1e3 - blocked);
        steps.push(stepped.as_secs_f64() * 1e3);
        if let Some(path) = o.screenshot.as_ref().filter(|_| n == o.at.unwrap_or(o.frames)) {
            view.renderer.save_png(path).map_err(one)?;
        }
    }
    session.save_record().map_err(one)?;
    let _ = std::fs::remove_dir_all(saves);
    let gpu_of = |f: fn(&GpuTimes) -> f64| MeanP99Max::of(&gpu.iter().map(f).collect::<Vec<_>>());
    let r = &view.renderer;
    let mut report = serde_json::json!({
        "frames": o.frames, "resolution": size, "device": r.device_name(),
        "screenshot": o.screenshot, "draw": r.stats(), "gpu_memory": r.gpu_memory(),
        "late_pipelines": r.late_pipelines(), "validation": r.validation(),
        "validation_messages": validation_messages(),
        "allocs": { "per_frame_max": per_frame_max, "total": total },
        "player": session.game.player_position().to_array(),
    });
    // Without `--bench` two equal runs print equal reports.
    if o.bench {
        report["load_ms"] = load_ms.round().into();
        report["frame_ms"] = serde_json::json!(MeanP99Max::of(&frame));
        report["cpu_work_ms"] = serde_json::json!(MeanP99Max::of(&work));
        report["step_ms"] = serde_json::json!(MeanP99Max::of(&steps));
        report["gpu_ms"] = serde_json::json!(gpu_of(|g| g.total_ms));
        report["gpu_pass_ms"] = serde_json::json!({
            "shadow": gpu_of(|g| g.shadow_ms), "forward": gpu_of(|g| g.forward_ms),
            "post": gpu_of(|g| g.post_ms), "ui": gpu_of(|g| g.ui_ms),
        });
    }
    println!("{}", serde_json::to_string_pretty(&report).expect("report serializes"));
    Ok(())
}

fn main() -> ExitCode {
    let result = options(std::env::args().skip(1))
        .map_err(|e| vec![e])
        .and_then(|o| if o.headless { headless(o) } else { play(o) });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(errors) => {
            errors.iter().for_each(|e| eprintln!("{e}"));
            ExitCode::FAILURE
        }
    }
}
