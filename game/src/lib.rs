//! The first playable test world, without drawing: a window loop samples input, calls
//! `Game::step` at 60 Hz, `Game::sounds`, and reads what to draw.

pub mod content;
pub mod sound;
mod systems;
pub mod world;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use angine_engine::anim::Palette;
use angine_engine::audio::{Audio, PlayOptions};
use angine_engine::core::error::AngineError;
use angine_engine::core::input::{ActionMap, StepInput};
use angine_engine::core::system::Scheduler;
use angine_engine::particles::Batches;
use angine_engine::render::Camera;
use angine_engine::save::SaveStore;
use angine_engine::ui::{Align, Choice, DEFAULT_FONT, Font, Rect, Size, Ui, WHITE};
use angine_pack::Package;
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

pub use content::{Content, ITEMS, SOUNDS};
pub use sound::SoundBank;
pub use systems::LOOK;
pub use world::World;

const SLOT: &str = "auto";
/// shortcut: a save is the input log since the level started, so loading replays it (bit-identical,
/// but load time grows with play time). Replace with a state snapshot when `Bodies`, `Character`,
/// `Weapon` and `anim::Player` can save theirs. 30 minutes of play; after that checkpoints are refused.
const LOG_STEPS: usize = 60 * 60 * 30;

#[derive(Serialize, Deserialize)]
struct SaveData {
    actions: Vec<String>,
    axes: Vec<String>,
    log: Vec<(u64, u64, u64, [f32; 8])>,
}

/// Something of the level to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw {
    /// Every instance of this node of the level package, placed by the given matrix.
    Node(u32),
    /// `level().pieces[i]`: draw its meshes with the given matrix.
    Piece(u32),
}

pub struct Game {
    content: &'static Content,
    world: World,
    scheduler: Scheduler<World>,
    log: Vec<StepInput>,
    log_full: bool,
    store: Option<SaveStore<SaveData>>,
    ui: Ui<'static>,
}

impl Game {
    /// `assets` holds `test_world.glb`, `person.glb` and `hands.glb`; `data` is `game/data`.
    pub fn load(assets: impl AsRef<Path>, data: impl AsRef<Path>) -> Result<Game, Vec<AngineError>> {
        let content: &'static Content = Box::leak(Box::new(Content::load(assets.as_ref(), data.as_ref())?));
        let font = Font::load(DEFAULT_FONT, 1080, false).map_err(|e| vec![e])?;
        let mut ui = Ui::new(font, 1920, 4096);
        ui.clear();
        Ok(Game {
            content,
            world: World::new(content)?,
            scheduler: systems::scheduler(),
            log: Vec::with_capacity(LOG_STEPS),
            log_full: false,
            store: None,
            ui,
        })
    }

    /// Where checkpoints go. Without it a checkpoint reports that it could not save.
    pub fn set_save_dir(&mut self, dir: impl Into<PathBuf>) -> Result<(), AngineError> {
        self.store = Some(SaveStore::open_in(dir, env!("CARGO_PKG_VERSION"))?);
        Ok(())
    }

    /// The bindings the drawer's `InputSampler` must use.
    pub fn action_map(&self) -> &ActionMap {
        &self.content.map
    }

    /// One 60 Hz step. The `load` and `reset` actions act at once and allocate.
    pub fn step(&mut self, input: &StepInput) {
        let pressed = |n: &str| self.content.map.action(n).is_some_and(|a| input.pressed(a));
        if pressed("reset") {
            return self.reset();
        }
        if pressed("load") {
            self.load_checkpoint();
            return;
        }
        if self.log.len() < LOG_STEPS {
            self.log.push(*input);
        } else {
            self.log_full = true;
        }
        self.simulate(*input);
        if std::mem::take(&mut self.world.checkpoint) {
            let saved = self.save();
            self.world.checkpoints += 1;
            self.world.notice = (if saved { "hud.saved" } else { "hud.save_failed" }, 180);
        }
        if let Some(report) = self.store.as_ref().and_then(SaveStore::poll)
            && report.result.is_err()
        {
            self.world.notice = ("hud.save_failed", 180);
        }
    }

    fn simulate(&mut self, input: StepInput) {
        self.world.input = input;
        self.scheduler.step(&mut self.world);
        self.world.steps += 1;
    }

    /// Queues the checkpoint. Allocates the copy of the log.
    fn save(&mut self) -> bool {
        let Some(store) = self.store.as_ref().filter(|_| !self.log_full) else { return false };
        let data = SaveData {
            actions: self.content.map.action_names().to_vec(),
            axes: self.content.map.axis_names().to_vec(),
            log: self.log.iter().map(|s| (s.held, s.pressed, s.released, s.axes)).collect(),
        };
        store.checkpoint(SLOT, "checkpoint_01", self.world.steps / 60, &self.world.story, data).is_ok()
    }

    /// The level as it started.
    pub fn reset(&mut self) {
        // The content built a world once already, so building it again cannot fail unless the
        // data files changed under the running game; then the old world stays.
        if let Ok(world) = World::new(self.content) {
            self.world = world;
            self.scheduler = systems::scheduler();
            self.log.clear();
            self.log_full = false;
        }
    }

    /// Goes back to the last checkpoint. False when there is none or it does not fit this game.
    pub fn load_checkpoint(&mut self) -> bool {
        let loaded = self.store.as_ref().and_then(|s| s.load(SLOT).ok());
        let Some(loaded) = loaded.filter(|l| {
            l.game.actions == self.content.map.action_names() && l.game.axes == self.content.map.axis_names()
        }) else {
            self.world.notice = ("hud.load_failed", 180);
            return false;
        };
        self.reset();
        for &(held, pressed, released, axes) in &loaded.game.log {
            let input = StepInput { held, pressed, released, axes };
            self.log.push(input);
            self.simulate(input);
            self.world.sounds.clear();
            if std::mem::take(&mut self.world.checkpoint) {
                self.world.checkpoints += 1;
                self.world.notice = ("hud.saved", 180);
            }
        }
        // The story is saved by the engine too; a difference means data changed since the save.
        let same = serde_json::to_string(&self.world.story.save()).ok() == serde_json::to_string(&loaded.story).ok();
        self.world.notice = (if same { "hud.loaded" } else { "hud.load_failed" }, 180);
        same
    }

    /// Plays what happened since the last call.
    pub fn sounds(&mut self, audio: &mut Audio, bank: &SoundBank) {
        let eye = self.world.eye();
        let view = self.world.view();
        // A full queue or a bad value drops the sound; it is counted by the mixer.
        let _ = audio.set_listener(eye.to_array(), (view * Vec3::NEG_Z).to_array(), (view * Vec3::Y).to_array());
        for (sound, at) in self.world.sounds.drain(..) {
            if let Some(s) = bank.get(sound) {
                let _ = audio.play(s, PlayOptions { volume: 0.6, ..Default::default() }.at(at.to_array(), 1.5, 40.0));
            }
        }
        audio.update();
    }

    // ------------------------------------------------------------ what to draw

    pub fn level(&self) -> &Package {
        &self.content.level
    }
    /// The model and skeleton of every person.
    pub fn person(&self) -> &content::Rig {
        &self.content.person
    }
    pub fn hands_model(&self) -> &content::Rig {
        &self.content.hands
    }
    /// Everything else, read-only.
    pub fn world(&self) -> &World {
        &self.world
    }
    pub fn scheduler(&self) -> &Scheduler<World> {
        &self.scheduler
    }

    /// Eye, yaw and pitch between the last two steps.
    pub fn eye(&self, alpha: f32) -> (Vec3, f32, f32) {
        let w = &self.world;
        let feet = w.previous_feet.lerp(w.player.position, alpha);
        (feet + Vec3::Y * world::EYE, w.yaw, w.pitch)
    }

    pub fn camera(&self, alpha: f32, fov_y: f32, aspect: f32) -> Camera {
        let (eye, _, _) = self.eye(alpha);
        let view = self.world.view();
        Camera::perspective(eye, eye + view * Vec3::NEG_Z, view * Vec3::Y, fov_y, aspect, 0.05, 200.0)
    }

    /// True for a level node the game places itself: skip its instances in the static pass.
    pub fn is_dynamic(&self, node: u32) -> bool {
        let w = &self.world;
        let props = w.crates.iter().chain([&w.ball, &w.door]).chain(&w.items).chain(w.targets.iter().map(|t| &t.prop));
        props.map(|p| p.node).chain(w.breakables.iter().copied()).any(|n| n == node)
    }

    /// Every moving or breakable thing of the level, interpolated.
    pub fn objects(&self, alpha: f32, mut emit: impl FnMut(Draw, Mat4)) {
        let w = &self.world;
        let props = w.crates.iter().chain([&w.ball, &w.door]).chain(&w.items).chain(w.targets.iter().map(|t| &t.prop));
        let matrix = |p: angine_engine::physics::Pose| Mat4::from_rotation_translation(p.rotation(), p.position());
        for p in props {
            if let Some(body) = p.body.and_then(|h| w.bodies.get(h)) {
                let scale = world::node_pose(&self.content.level, p.node).2;
                emit(Draw::Node(p.node), matrix(body.pose_between(alpha)) * Mat4::from_scale(scale));
            }
        }
        w.fractures.draw(&w.bodies, alpha, |mesh, pose| {
            if mesh & world::INTACT != 0 {
                let node = w.breakables[(mesh ^ world::INTACT) as usize];
                let scale = world::node_pose(&self.content.level, node).2;
                emit(Draw::Node(node), matrix(pose) * Mat4::from_scale(scale));
            } else {
                emit(Draw::Piece(mesh), matrix(pose));
            }
        });
    }

    /// (NPC index as in `world().npcs`, model matrix, bone palette, dead) of every person.
    pub fn characters(&self, alpha: f32, mut emit: impl FnMut(usize, Mat4, &Palette, bool)) {
        let w = &self.world;
        let mut palette = Palette::default();
        for (i, a) in w.actors.iter().enumerate() {
            let (from, from_yaw) = a.previous;
            let turn = (w.npcs.anim(i).yaw - from_yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            let model = Mat4::from_rotation_translation(
                Quat::from_rotation_y(from_yaw + turn * alpha),
                from.lerp(w.npcs.position(i), alpha),
            );
            a.player.render(alpha, &mut palette);
            emit(i, model * self.content.person.armature, &palette, a.dead);
        }
    }

    /// The hands' model matrix (their palette goes into `palette`), and the level node of the held item
    /// with its model matrix.
    pub fn hands(&self, alpha: f32, palette: &mut Palette) -> (Mat4, Option<(u32, Mat4)>) {
        let (eye, _, _) = self.eye(alpha);
        let model = Mat4::from_rotation_translation(self.world.view(), eye) * self.content.hands.armature;
        self.world.hands.render(alpha, palette);
        let held = self.world.current.and_then(|i| {
            let socket = self.content.hands.skeleton.socket("hand_r")?;
            Some((self.world.items[i].node, palette.socket_world(model, socket)))
        });
        (model, held)
    }

    pub fn particles(&mut self, alpha: f32) -> Batches<'_> {
        let camera = systems::camera(self.world.eye(), self.world.view());
        self.world.particles.pack(&camera, alpha)
    }

    /// Rebuilds the font for a new window size. Allocates.
    pub fn resize_ui(&mut self, width: u32, height: u32) -> Result<(), AngineError> {
        if width > 0 && height > 0 {
            self.ui = Ui::new(Font::load(DEFAULT_FONT, height, false)?, width, 4096);
        }
        Ok(())
    }

    /// The HUD of this frame. `fps` is the drawer's own measurement.
    pub fn draw_ui(&mut self, fps: u32) -> &Ui<'static> {
        let (w, ui) = (&self.world, &mut self.ui);
        let text = &self.content.text;
        let line = |key: &str| text.get(key).map_or("?", String::as_str);
        ui.clear();
        ui.crosshair();
        if let Some((prompt, _)) = w.prompt {
            ui.prompt(w.story.text(prompt), w.story.hold_progress());
        }
        if let Some((speaker, lines)) = w.story.subtitle() {
            ui.subtitle(speaker.map(|a| w.story.actor_name(a)), lines);
        }
        let mut choices: [Choice; 3] = std::array::from_fn(|_| Choice { label: "", disabled: None });
        let mut count = 0;
        while count < choices.len()
            && let Some(c) = w.choice(count)
        {
            choices[count] = c;
            count += 1;
        }
        ui.choices(&choices[..count], usize::MAX);
        let mut times = [("", 0.0); 7];
        let mut rows = 0;
        for (slot, t) in times.iter_mut().zip(self.scheduler.timings()) {
            *slot = (t.name, (t.last_us / 1000.0) as f32);
            rows += 1;
        }
        ui.timings(fps, &times[..rows]);
        let keys = ["move", "jump", "use", "fire", "reload", "slot", "save"];
        let mut rows = [("", ""); 7];
        for (row, key) in rows.iter_mut().zip(keys) {
            let mut name = [0; 32];
            let mut bound = [0; 32];
            *row = (line(joined(&mut name, key, "")), line(joined(&mut bound, key, ".key")));
        }
        ui.keys(line("keys.title"), &rows);
        if let Some(i) = w.current {
            let mut buffer = [0u8; 32];
            let mut out = &mut buffer[..];
            let weapon = &w.weapons[i];
            let written = {
                use std::io::Write as _;
                let _ = write!(out, "{} / {}", weapon.ammo(), weapon.reserve());
                32 - out.len()
            };
            let safe = ui.safe();
            let corner = Rect(safe.0 + safe.2 - 300.0, safe.1 + safe.3 - 60.0, 300.0, 60.0);
            ui.text(corner, std::str::from_utf8(&buffer[..written]).unwrap_or(""), Size::Subtitle, Align::Right, WHITE);
        }
        if w.notice.1 > 0 {
            let safe = ui.safe();
            ui.text(
                Rect(safe.0, safe.1 + safe.3 - 60.0, 600.0, 60.0),
                line(w.notice.0),
                Size::Body,
                Align::Left,
                WHITE,
            );
        }
        ui
    }

    /// All simulation state as text; floats print exactly. Allocates; for tests.
    pub fn snapshot(&mut self) -> String {
        let mut out = String::new();
        let w = &self.world;
        let _ = writeln!(out, "step {} yaw {:?} pitch {:?}", w.steps, w.yaw, w.pitch);
        let _ = writeln!(out, "player {:?} {:?}", w.player.position, w.player.velocity);
        for (h, b) in w.bodies.iter() {
            let _ = writeln!(out, "body {h:?} {:?} {:?} {:?} {}", b.pose(), b.velocity(), b.spin(), b.is_asleep());
        }
        let _ = writeln!(out, "npcs {}", serde_json::to_string(&w.npcs.save()).unwrap_or_default());
        let _ = writeln!(out, "story {}", serde_json::to_string(&w.story.save()).unwrap_or_default());
        let _ = writeln!(out, "broken {}", serde_json::to_string(&w.fractures.save(&w.bodies)).unwrap_or_default());
        for weapon in &w.weapons {
            let _ = writeln!(out, "weapon {:?} {} {}", weapon.state(), weapon.ammo(), weapon.reserve());
        }
        let _ = writeln!(out, "held {:?} {:?} {:?} {:?}", w.owned, w.current, w.carried, w.door_open);
        for t in &w.targets {
            let _ = writeln!(out, "target {} {}", t.left, t.hits);
        }
        let mut palette = Palette::default();
        w.hands.render(1.0, &mut palette);
        let _ = writeln!(out, "hands {:?}", palette.rows());
        for a in &w.actors {
            a.player.render(1.0, &mut palette);
            let _ = writeln!(out, "person {:?}", palette.rows());
        }
        let batches = self.particles(1.0);
        for i in batches.alpha.iter().chain(batches.additive) {
            let _ = writeln!(out, "particle {:?} {:?} {:?}", i.position, i.size, i.colour);
        }
        out
    }
}

/// `keys.<key><suffix>` without a heap string.
fn joined<'a>(buffer: &'a mut [u8; 32], key: &str, suffix: &str) -> &'a str {
    let mut n = 0;
    for part in ["keys.", key, suffix] {
        buffer[n..n + part.len()].copy_from_slice(part.as_bytes());
        n += part.len();
    }
    std::str::from_utf8(&buffer[..n]).unwrap_or("")
}
