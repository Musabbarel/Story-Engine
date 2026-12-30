//! The program of a first-person game: a window, or recorded input replayed without one, with pause and
//! settings menu, frame limit, player settings, record and headless report. The game is a [`FirstPerson`].
//!
//! Actions read here: `pause`, `crouch` (hold or toggle), `reset`, `load`. Menu lines: `menu.title`,
//! `menu.continue`, `menu.reset`, `menu.volume`, `menu.sensitivity`, `menu.invert`, `menu.dither`,
//! `menu.fullscreen`, `menu.quit`, `menu.frame_limit`, `menu.crouch_toggle`, `menu.camera_dip`,
//! `menu.loading`. A missing one is an error at the start.
//!
//! The binary installs `core::measure::CountingAlloc` for the report's `allocs`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use winit::event::{DeviceEvent, ElementState, WindowEvent};
use winit::window::{CursorGrabMode, Fullscreen, Window};

use super::hud;
use super::level::fail;
use crate::app::{Picture, Program, RenderSize, run_program};
use crate::audio::{Audio, Bus};
use crate::core::error::{self, EngineError, Errors};
use crate::core::input::{ActionMap, GamepadPoller, InputSampler, RawEvent, Recorder, Replayer, StepInput, winit_edge};
use crate::core::measure::{self, Scope, Scopes};
use crate::core::names::closest;
use crate::core::pacing::{Pacer, TARGET_FPS};
use crate::core::step::FixedStep;
use crate::render::{GpuTimes, Outcome, RenderConfig, Renderer, validation_messages};
use crate::save::{SaveStore, Settings, data_dir};
use crate::ui::{Align, Item, MenuActions, MenuInput, MenuState, Rect, Size, Ui, WHITE};

/// A list in the pause menu, such as the places of the game; choosing steps the game with that action, so
/// that recordings replay it.
pub struct MenuChoice {
    /// Line key of the row.
    pub label: &'static str,
    /// Line key of each option, and the input action that chooses it.
    pub options: &'static [(&'static str, &'static str)],
    pub current: usize,
}

/// What the runner needs of a game.
pub trait FirstPerson {
    fn action_map(&self) -> &ActionMap;
    /// One 60 Hz step.
    fn step(&mut self, input: &StepInput);
    /// The line of this key in the game's language.
    fn text(&self, key: &str) -> &str;
    /// Where the player's feet are, for the report.
    fn position(&self) -> glam::Vec3;
    /// Saves go here from now on; `version` is that of the game.
    fn set_save_dir(&mut self, dir: &Path, version: &str) -> Result<(), Errors>;
    /// The player's settings, at the start and whenever the menu closes. The runner does volumes, mouse, keys,
    /// crouch, dither, window and frame limit itself; what is left is `camera_dip`, `language`, `hold_to_press`,
    /// `subtitle_size` and `subtitle_background`.
    fn settings(&mut self, _: &Settings) {}
    fn menu_choice(&self) -> Option<MenuChoice> {
        None
    }
    /// (name of the game, its author) for the menu's Credits screen. An empty name shows `About::title`.
    fn credits(&self) -> (&str, &str) {
        ("", "")
    }

    fn open_audio(&mut self, audio: &Audio);
    /// Plays what happened since the last call. The runner calls `Audio::update` after it.
    fn sounds(&mut self, audio: &mut Audio);

    /// Makes what drawing needs; may load in the background until `ready`.
    fn load(&mut self, renderer: &mut Renderer) -> Result<(), Errors>;
    fn ready(&self) -> bool;
    /// The HUD's draw list; the runner draws the pause menu into it.
    fn ui(&mut self) -> &mut Ui<'static>;
    /// The scene at `alpha` between the last two steps, for a screen of `size` pixels.
    fn prepare(&mut self, renderer: &mut Renderer, size: (u32, u32), alpha: f32) -> Result<(), Errors>;
    /// Draws what `prepare` built, under the UI. With `hud_fps` it writes the HUD first; without, the UI
    /// is the runner's menu.
    fn present(
        &mut self,
        renderer: &mut Renderer,
        size: (u32, u32),
        hud_fps: Option<u32>,
        scopes: &mut Scopes,
    ) -> Result<Outcome, Errors>;
}

/// What names the program.
pub struct About {
    pub binary: &'static str,
    pub title: &'static str,
    /// Folder of the player's saves and settings.
    pub game_id: &'static str,
    pub version: &'static str,
    pub render: RenderConfig,
}

/// How long a headless run waits for `FirstPerson::ready`.
const LOAD_LIMIT: Duration = Duration::from_secs(30);

/// Half an hour of recorded steps.
const RECORD_STEPS: usize = 60 * 60 * 30;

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
    picture: Picture,
}

fn options(binary: &str, mut args: impl Iterator<Item = String>) -> Result<Options, EngineError> {
    let usage = format!(
        "{binary} [--record FILE] [PICTURE] | --headless --frames N [--input FILE] [--size WxH] \
         [--screenshot PNG [--at FRAME]] [--record FILE] [--bench] [PICTURE]; \
         PICTURE: [--render WxH|native] [--aa] [--smooth]"
    );
    let bad = |what: &str, got: String| EngineError::new(error::BAD_VALUE, what, got, &usage);
    let mut o = Options::default();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or_else(|| EngineError::new(error::MISSING_VALUE, &a, "no value", &usage));
        let size = |v: String| {
            let parts = v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
            parts.filter(|&(w, h): &(u32, u32)| w > 0 && h > 0).ok_or_else(|| bad(&a, v))
        };
        let number = |v: String| v.parse::<u32>().ok().filter(|&n| n > 0).ok_or_else(|| bad(&a, v));
        match a.as_str() {
            "--headless" => o.headless = true,
            "--bench" => o.bench = true,
            "--frames" => o.frames = number(value()?)?,
            "--at" => o.at = Some(number(value()?)?),
            "--size" => o.size = Some(size(value()?)?),
            "--aa" => o.picture.anti_alias = true,
            "--smooth" => o.picture.smooth_textures = true,
            "--render" => {
                let v = value()?;
                o.picture.size = if v == "native" {
                    RenderSize::Native
                } else {
                    let (w, h) = size(v)?;
                    RenderSize::Fixed(w, h)
                };
            }
            "--input" => o.input = Some(value()?.into()),
            "--record" => o.record = Some(value()?.into()),
            "--screenshot" => o.screenshot = Some(value()?.into()),
            _ => return Err(EngineError::new(error::UNKNOWN_ARGUMENT, "argument", format!("`{a}`"), &usage)),
        }
    }
    let only_headless = o.bench || o.frames > 0 || o.at.is_some() || o.input.is_some() || o.screenshot.is_some();
    if only_headless && !o.headless {
        return Err(bad("--headless", "absent".into()));
    }
    if o.headless && o.frames == 0 {
        return Err(bad("--frames", "absent".into()));
    }
    Ok(o)
}

/// The game, its pause menu and what was recorded: the same in the window and without one.
struct Session<G> {
    game: G,
    paused: bool,
    quit: bool,
    /// The Credits screen is over the pause menu.
    credits: bool,
    credits_label: String,
    back_label: String,
    game_name: String,
    author: String,
    /// `About::title`.
    title: &'static str,
    /// The game's actions under the player's keys.
    map: ActionMap,
    sampler: InputSampler,
    menu_sampler: InputSampler,
    menu_map: ActionMap,
    menu: MenuState,
    actions: MenuActions,
    settings: Settings,
    store: Option<SaveStore<()>>,
    record: Option<(Recorder, PathBuf)>,
    /// What the menu's list stands on; acted on when the menu closes.
    chosen: usize,
    scopes: Scopes,
}

/// The lines `menu.<name>`.
const MENU: [&str; 13] = [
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
    "loading",
];

/// Lines and actions of the menu that the game does not have.
fn check(game: &impl FirstPerson) -> Result<(), Errors> {
    let (map, choice) = (game.action_map(), game.menu_choice());
    let menu = MENU.iter().map(|k| format!("menu.{k}"));
    let own = choice.iter().flat_map(|c| [c.label].into_iter().chain(c.options.iter().map(|o| o.0)));
    let missing = menu.chain(own.map(str::to_owned)).filter(|k| game.text(k) == "?");
    let mut errors: Vec<EngineError> =
        missing.map(|k| fail("menu", format!("no line `{k}`"), "in every language of story/lang")).collect();
    let chosen = choice.iter().flat_map(|c| c.options.iter().map(|o| o.1));
    for name in ["pause", "reset"].into_iter().chain(chosen).filter(|n| map.action(n).is_none()) {
        let near = closest(name, map.action_names().iter().map(String::as_str));
        errors.push(fail("input.ron", format!("no action `{name}`"), near));
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.into()) }
}

impl<G: FirstPerson> Session<G> {
    fn new(game: G, record: Option<PathBuf>, store: Option<SaveStore<()>>) -> Result<Self, Errors> {
        check(&game)?;
        // The menu's keys, plus what closes it again.
        let menu_text = include_str!("../ui/menu.ron").replacen(
            "actions: {",
            "actions: { \"pause\": [Key(Escape), Pad(Start)],",
            1,
        );
        let menu_map = ActionMap::from_ron_str(&menu_text, "menu.ron")?;
        let actions = MenuActions::bind(&menu_map).ok_or_else(|| {
            EngineError::new(error::BAD_VALUE, "menu.ron", "an action is missing", "every menu action")
        })?;
        let keys = game.action_map().config();
        let settings = store.as_ref().map_or_else(
            || Settings::new(keys.clone()),
            |s| {
                let (settings, problems) = s.load_settings(keys);
                problems.iter().for_each(|p| eprintln!("{p}"));
                settings
            },
        );
        // The names are those of the game's own map, so the ids are too.
        let map = ActionMap::from_config(&settings.bindings, "settings.ron")?;
        let mut session = Session {
            sampler: InputSampler::new(map.clone()),
            map,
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
            credits: false,
            credits_label: String::new(),
            back_label: String::new(),
            game_name: String::new(),
            author: String::new(),
            title: "",
            chosen: 0,
            scopes: Scopes::default(),
        };
        session.apply_settings();
        Ok(session)
    }

    fn current_choice(&self) -> usize {
        self.game.menu_choice().map_or(0, |c| c.current)
    }

    fn pause(&mut self, paused: bool) {
        if paused != self.paused {
            self.paused = paused;
            self.credits = false;
            self.menu.focus = 0;
            if paused {
                self.chosen = self.current_choice();
            }
            // Forget what was held: it was meant for the other screen.
            self.sampler.set_map(self.map.clone());
            self.apply_settings();
            self.menu_sampler.set_map(self.menu_map.clone());
            if !paused {
                self.save_settings();
            }
            if !paused
                && let Some(c) = self.game.menu_choice()
                && self.chosen != c.current
                && let Some(&(_, action)) = c.options.get(self.chosen)
            {
                self.act(action);
            }
        }
    }

    fn save_settings(&self) {
        if let Some(store) = &self.store
            && let Err(e) = store.save_settings(&self.settings)
        {
            eprintln!("{e}");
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
        self.game.settings(&self.settings);
        // The UI borrows the game mutably. Keep localized credits across frames until settings change.
        for (key, fallback, label) in
            [("menu.credits", "Credits", &mut self.credits_label), ("menu.back", "Back", &mut self.back_label)]
        {
            let text = self.game.text(key);
            (if text == "?" { fallback } else { text }).clone_into(label);
        }
        let (game, author) = self.game.credits();
        game.clone_into(&mut self.game_name);
        author.clone_into(&mut self.author);
    }

    /// One 60 Hz step of the game, which is not paused.
    fn step(&mut self, input: StepInput) {
        if let Some((recorder, _)) = &mut self.record {
            recorder.record(input);
        }
        let pressed = |n: &str| self.game.action_map().action(n).is_some_and(|a| input.pressed(a));
        if pressed("pause") {
            self.pause(true);
        } else {
            let choice = self.game.menu_choice();
            if pressed("reset") || pressed("load") || choice.is_some_and(|c| c.options.iter().any(|o| pressed(o.1))) {
                self.sampler.release_toggles();
            }
            self.game.step(&input);
        }
    }

    /// Draws the pause menu into the game's UI and acts on it.
    fn menu(&mut self, cursor: [f32; 2]) {
        let step = self.menu_sampler.sample();
        if self.credits {
            let close = ["pause", "accept", "click"];
            self.credits = !close.iter().any(|a| self.menu_map.action(a).is_some_and(|a| step.pressed(a)));
            let game = if self.game_name.is_empty() { self.title } else { &self.game_name };
            let ui = self.game.ui();
            ui.clear();
            return hud::credits(ui, game, &self.author, &self.back_label);
        }
        if self.menu_map.action("pause").is_some_and(|a| step.pressed(a)) {
            return self.pause(false);
        }
        // Owned: the UI is borrowed from the game while the menu is built.
        let text = |key: &str| self.game.text(key).to_owned();
        let [title, resume, reset, volume_label, sense, invert, dither, fullscreen, quit, limit_label, crouch, dip] = [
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
        ]
        .map(|k| text(&format!("menu.{k}")));
        let choice = self.game.menu_choice();
        let label = choice.as_ref().map_or_else(String::new, |c| text(c.label));
        let names: Vec<String> =
            choice.as_ref().map_or_else(Vec::new, |c| c.options.iter().map(|o| text(o.0)).collect());
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let s = &mut self.settings;
        let mut volume = s.volumes.master.min(1.0);
        let mut sensitivity = (s.mouse_sensitivity - 0.2) / 2.8;
        let mut limit = usize::from(s.frame_cap == 30);
        let mut items = vec![
            (resume.as_str(), Item::Button),
            (&reset, Item::Button),
            (&volume_label, Item::Slider(&mut volume)),
            (&sense, Item::Slider(&mut sensitivity)),
            (&invert, Item::Toggle(&mut s.invert_y)),
            (&dither, Item::Toggle(&mut s.dither)),
            (&fullscreen, Item::Toggle(&mut s.fullscreen)),
            (&limit_label, Item::Choice(&mut limit, &["60 FPS", "30 FPS"])),
            (&crouch, Item::Toggle(&mut s.crouch_toggle)),
            (&dip, Item::Toggle(&mut s.camera_dip)),
            (&self.credits_label, Item::Button),
            (&quit, Item::Button),
        ];
        if choice.is_some() {
            items.insert(2, (&label, Item::Choice(&mut self.chosen, &names)));
        }
        let last = items.len() - 1;
        let ui = self.game.ui();
        ui.clear();
        let chosen = ui.menu(&title, &mut items, &mut self.menu, &self.actions, MenuInput { step, cursor });
        drop(items);
        s.frame_cap = if limit == 1 { 30 } else { 60 };
        s.volumes.master = volume;
        s.mouse_sensitivity = 0.2 + sensitivity * 2.8;
        match chosen {
            Some(0) => self.pause(false),
            Some(1) => {
                self.pause(false);
                self.act("reset");
            }
            Some(i) if i == last => self.quit = true,
            Some(i) if i == last - 1 => self.credits = true,
            _ => {}
        }
    }

    /// One frame of `size` pixels: the world, then the HUD or the pause menu under `cursor`.
    fn draw(
        &mut self,
        renderer: &mut Renderer,
        size: (u32, u32),
        alpha: f32,
        fps: u32,
        cursor: [f32; 2],
    ) -> Result<Outcome, Errors> {
        self.game.prepare(renderer, size, alpha)?;
        if self.paused {
            self.menu(cursor);
        }
        if !self.game.ready() {
            let text = self.game.text("menu.loading").to_owned();
            let ui = self.game.ui();
            ui.clear();
            let screen = ui.screen();
            ui.text(Rect(0.0, 500.0, screen.2, 80.0), &text, Size::Large, Align::Center, WHITE);
        }
        let hud = (!self.paused && self.game.ready()).then_some(fps);
        self.game.present(renderer, size, hud, &mut self.scopes)
    }

    fn save_record(&self) -> Result<(), EngineError> {
        match &self.record {
            Some((recorder, path)) => recorder.save(path, self.game.action_map()),
            None => Ok(()),
        }
    }
}

struct Running {
    renderer: Renderer,
    step: FixedStep,
    last: Instant,
    audio: Audio,
    gamepad: Option<GamepadPoller>,
    captured: bool,
    cursor: [f32; 2],
    fps: f32,
    fullscreen: bool,
}

struct Play<G> {
    session: Session<G>,
    render: RenderConfig,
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

impl<G: FirstPerson> Program for Play<G> {
    fn start(&mut self, window: &Window) -> Result<(), Errors> {
        let mut renderer = Renderer::new(window, &self.render)?;
        self.session.game.load(&mut renderer)?;
        let audio = Audio::open();
        if let Some(note) = &audio.output().note {
            eprintln!("{note}");
        }
        self.session.game.open_audio(&audio);
        let gamepad = GamepadPoller::new().map_err(|e| eprintln!("{e}")).ok();
        self.running = Some(Running {
            renderer,
            step: FixedStep::new(),
            last: Instant::now(),
            audio,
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
            WindowEvent::Resized(size) => {
                r.renderer.mark_resized();
                if !session.settings.fullscreen && size.width >= 320 && size.height >= 240 {
                    session.settings.window_size = (size.width, size.height);
                }
            }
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

    fn frame(&mut self, window: &Window) -> Result<bool, Errors> {
        let Some(r) = &mut self.running else { return Ok(true) };
        let session = &mut self.session;
        if let Some(pad) = &mut r.gamepad {
            pad.poll(if session.paused { &mut session.menu_sampler } else { &mut session.sampler });
        }
        let now = Instant::now();
        let elapsed = now - std::mem::replace(&mut r.last, now);
        r.fps += (1.0 / elapsed.as_secs_f32().max(1e-3) - r.fps) * 0.05;
        let plan = r.step.advance(elapsed);
        if session.game.ready() {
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
        r.renderer.post.dither = f32::from(u8::from(s.dither));
        // A full queue drops the change until the next frame.
        let v = s.volumes;
        for (bus, volume) in [
            (Bus::Master, v.master),
            (Bus::Music, v.music),
            (Bus::Voice, v.voice),
            (Bus::Effects, v.effects),
            (Bus::Ambience, v.ambience),
        ] {
            let _ = r.audio.set_bus_volume(bus, volume);
        }
        if s.fullscreen != r.fullscreen {
            r.fullscreen = s.fullscreen;
            window.set_fullscreen(r.fullscreen.then_some(Fullscreen::Borderless(None)));
        }
        let size = window.inner_size();
        let was_paused = session.paused;
        let alpha = if session.paused { 1.0 } else { plan.alpha };
        let fps = r.fps.round() as u32;
        session.draw(&mut r.renderer, (size.width, size.height), alpha, fps, r.cursor)?;
        if was_paused && !session.paused {
            r.captured = capture(window, true);
        }
        session.game.sounds(&mut r.audio);
        r.audio.update();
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

fn play<G: FirstPerson>(
    about: &About,
    render: RenderConfig,
    record: Option<PathBuf>,
    mut game: G,
) -> Result<(), Errors> {
    let dir = data_dir(about.game_id)?;
    game.set_save_dir(&dir, about.version)?;
    let store = SaveStore::open_in(&dir, about.version)?;
    let mut session = Session::new(game, record, Some(store))?;
    session.title = about.title;
    let size = session.settings.window_size;
    let mut program = Play { session, render, running: None };
    run_program(about.title, size, &mut program)?;
    program.session.save_settings();
    Ok(program.session.save_record()?)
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

fn headless<G: FirstPerson>(
    about: &About,
    render: &RenderConfig,
    o: Options,
    load: impl FnOnce() -> Result<G, Errors>,
) -> Result<(), Errors> {
    let start = Instant::now();
    let mut game = load()?;
    // Never the player's own saves.
    let saves = std::env::temp_dir().join(format!("{}-{}", about.binary, std::process::id()));
    game.set_save_dir(&saves, about.version)?;
    let mut session = Session::new(game, o.record, None)?;
    session.title = about.title;
    let mut replay = match &o.input {
        Some(path) => Some(Replayer::load(path, session.game.action_map())?),
        None => None,
    };
    let size = o.size.unwrap_or((1280, 720));
    let mut renderer = Renderer::headless(size, render)?;
    session.game.load(&mut renderer)?;
    let wait = Instant::now();
    while !session.game.ready() {
        if wait.elapsed() > LOAD_LIMIT {
            let limit = "true once loaded; levels only arrive while `present` draws, so never skip it";
            return Err(fail("FirstPerson::ready", format!("false for {LOAD_LIMIT:?}"), limit).into());
        }
        session.draw(&mut renderer, size, 1.0, 0, [0.0; 2])?;
    }
    let load_ms = start.elapsed().as_secs_f64() * 1e3;
    let mut audio = Audio::offline(48_000);
    session.game.open_audio(&audio);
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
        let choice = session.current_choice();
        if !session.paused {
            // A replay that has ended holds nothing down.
            session.step(input.unwrap_or_default());
        }
        let stepped = started.elapsed();
        session.draw(&mut renderer, size, 1.0, TARGET_FPS, [0.0; 2])?;
        session.game.sounds(&mut audio);
        audio.update();
        let allocs = measure::section_end();
        // Opening, drawing and closing the menu allocate; the measure is of the game.
        // So does building the place gone to.
        if !session.paused && !resumed && session.current_choice() == choice {
            per_frame_max = allocs.max(per_frame_max);
            total += allocs;
        }
        // The offline mixer drains its command queue only when asked to.
        let _ = audio.render_into(&mut mixed);
        if let Some(t) = renderer.take_gpu_times() {
            gpu.push(t);
        }
        if let Some(p) = last.replace(started) {
            frame.push(started.duration_since(p).as_secs_f64() * 1e3);
        }
        let s = &session.scopes;
        let blocked = s.last_ms(Scope::FenceWait) + s.last_ms(Scope::Acquire);
        work.push(started.elapsed().as_secs_f64() * 1e3 - blocked);
        steps.push(stepped.as_secs_f64() * 1e3);
        if let Some(path) = o.screenshot.as_ref().filter(|_| n == o.at.unwrap_or(o.frames)) {
            renderer.save_png(path)?;
        }
    }
    session.save_record()?;
    let _ = std::fs::remove_dir_all(saves);
    let gpu_of = |f: fn(&GpuTimes) -> f64| MeanP99Max::of(&gpu.iter().map(f).collect::<Vec<_>>());
    let r = &renderer;
    let mut report = serde_json::json!({
        "frames": o.frames, "resolution": size, "device": r.device_name(),
        "screenshot": o.screenshot, "draw": r.stats(), "gpu_memory": r.gpu_memory(),
        "late_pipelines": r.late_pipelines(), "validation": r.validation(),
        "validation_messages": validation_messages(),
        "allocs": { "per_frame_max": per_frame_max, "total": total },
        "player": session.game.position().to_array(),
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
            "mirror": gpu_of(|g| g.mirror_ms),
        });
    }
    println!("{}", serde_json::to_string_pretty(&report).expect("report serializes"));
    Ok(())
}

/// The whole `main`: reads the arguments, then plays in a window or headless. `load` builds the game.
pub fn run<G: FirstPerson>(about: About, load: impl FnOnce() -> Result<G, Errors>) -> ExitCode {
    run_with(about, std::env::args().skip(1), load)
}

/// `run` for a game with arguments of its own: `args` is what is left after it took them.
pub fn run_with<G: FirstPerson>(
    about: About,
    args: impl Iterator<Item = String>,
    load: impl FnOnce() -> Result<G, Errors>,
) -> ExitCode {
    let result = options(about.binary, args).map_err(Errors::from).and_then(|o| {
        let mut render = about.render.clone();
        o.picture.apply(&mut render);
        if o.headless { headless(&about, &render, o, load) } else { play(&about, render, o.record, load()?) }
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(errors) => {
            eprintln!("{errors}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input::Key;

    /// Counts what reaches it.
    struct Fake {
        map: ActionMap,
        used: u32,
        settings: Option<Settings>,
    }

    impl FirstPerson for Fake {
        fn action_map(&self) -> &ActionMap {
            &self.map
        }
        fn step(&mut self, input: &StepInput) {
            self.used += u32::from(self.map.action("use").is_some_and(|a| input.pressed(a)));
        }
        fn text(&self, _: &str) -> &str {
            "line"
        }
        fn position(&self) -> glam::Vec3 {
            glam::Vec3::ZERO
        }
        fn set_save_dir(&mut self, _: &Path, _: &str) -> Result<(), Errors> {
            Ok(())
        }
        fn settings(&mut self, settings: &Settings) {
            self.settings = Some(settings.clone());
        }
        fn open_audio(&mut self, _: &Audio) {}
        fn sounds(&mut self, _: &mut Audio) {}
        fn load(&mut self, _: &mut Renderer) -> Result<(), Errors> {
            Ok(())
        }
        fn ready(&self) -> bool {
            true
        }
        fn ui(&mut self) -> &mut Ui<'static> {
            unreachable!("nothing is drawn")
        }
        fn prepare(&mut self, _: &mut Renderer, _: (u32, u32), _: f32) -> Result<(), Errors> {
            Ok(())
        }
        fn present(
            &mut self,
            _: &mut Renderer,
            _: (u32, u32),
            _: Option<u32>,
            _: &mut Scopes,
        ) -> Result<Outcome, Errors> {
            Ok(Outcome::Skipped)
        }
    }

    #[test]
    fn the_players_keys_reach_the_game_as_its_own_actions() {
        let dir = std::env::temp_dir().join(format!("story-engine-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = r#"{ "bindings": (actions: { "use": [Key(KeyT)] }, axes: {}), "hold_to_press": false }"#;
        std::fs::write(dir.join("settings.ron"), settings).unwrap();
        let bindings = r#"(actions: { "pause": [Key(Escape)], "reset": [Key(F5)], "use": [Key(KeyE)] }, axes: {})"#;
        let game = Fake { map: ActionMap::from_ron_str(bindings, "input.ron").unwrap(), used: 0, settings: None };
        let store = SaveStore::open_in(&dir, "0.1.0").unwrap();
        let mut s = Session::new(game, None, Some(store)).unwrap();
        let tap = |s: &mut Session<Fake>, key| {
            for down in [true, false] {
                s.sampler.apply(RawEvent::Key { key, down });
                let input = s.sampler.sample();
                s.step(input);
            }
            s.game.used
        };
        assert_eq!(tap(&mut s, Key::KeyE), 0, "the default key still works");
        assert_eq!(tap(&mut s, Key::KeyT), 1);
        assert!(!s.game.settings.as_ref().unwrap().hold_to_press);
        // The menu and back.
        s.pause(true);
        s.pause(false);
        assert_eq!(tap(&mut s, Key::KeyT), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
