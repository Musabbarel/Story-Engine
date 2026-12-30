//! The first playable test world, without drawing: a window loop samples input, calls
//! `Game::step` at 60 Hz, `Game::sounds`, and reads what to draw.

pub mod content;
pub mod drive;
mod save;
pub mod sound;
mod systems;
pub mod world;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use angine_engine::anim::Palette;
use angine_engine::audio::{Audio, PlayOptions, VoiceHandle};
use angine_engine::core::error::AngineError;
use angine_engine::core::input::{ActionMap, StepInput};
use angine_engine::core::system::Scheduler;
use angine_engine::particles::Batches;
use angine_engine::render::Camera;
use angine_engine::story::Space;
use angine_engine::ui::{Align, Choice, DEFAULT_FONT, Font, Rect, Size, Ui, WHITE};
use angine_pack::Package;
use glam::{Mat4, Quat, Vec3};

pub use content::{Content, ITEMS, SOUNDS};
pub use drive::{Away, Place, Ride};
pub use sound::SoundBank;
pub use systems::LOOK;
pub use world::World;

/// Something of the level to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw {
    /// Every instance of this node of the level package, placed by the given matrix.
    Node(u32),
    /// `level().pieces[i]`: draw its meshes with the given matrix.
    Piece(u32),
}

pub struct Game {
    content: Arc<Content>,
    world: World,
    /// The road or the lake while the player is there; the yard waits as it was.
    away: Option<Box<Away>>,
    /// The engine and skid loops of the vehicle.
    loops: [Option<VoiceHandle>; 2],
    scheduler: Scheduler<World>,
    saves: save::Saves,
    ui: Ui<'static>,
    /// The camera sinks a little on landing. Drawing only: the simulation is the same either way.
    pub camera_dip: bool,
}

impl Game {
    /// `assets` holds `test_world.glb`, `person.glb` and `hands.glb`; `data` is `game/data`.
    pub fn load(assets: impl AsRef<Path>, data: impl AsRef<Path>) -> Result<Game, Vec<AngineError>> {
        Self::load_level(assets, data, None)
    }

    /// `load` with a level package the caller built from the same `test_world.glb`.
    pub fn load_level(
        assets: impl AsRef<Path>,
        data: impl AsRef<Path>,
        level: Option<Package>,
    ) -> Result<Game, Vec<AngineError>> {
        let content = Arc::new(Content::load(assets.as_ref(), data.as_ref(), level)?);
        let font = Font::load(DEFAULT_FONT, 1080, false).map_err(|e| vec![e])?;
        let mut ui = Ui::new(font, 1920, 4096);
        ui.clear();
        Ok(Game {
            world: World::new(content.clone())?,
            content,
            away: None,
            loops: [None; 2],
            scheduler: systems::scheduler(),
            saves: save::Saves::new(),
            ui,
            camera_dip: true,
        })
    }

    /// The bindings the drawer's `InputSampler` must use.
    pub fn action_map(&self) -> &ActionMap {
        &self.content.map
    }

    /// One 60 Hz step. The `load` and `reset` actions act at once and allocate.
    pub fn step(&mut self, input: &StepInput) {
        let pressed = |n: &str| self.content.map.action(n).is_some_and(|a| input.pressed(a));
        if let Some(i) = Place::ACTIONS.iter().position(|a| pressed(a)) {
            self.travel(Place::ALL[i]);
            return;
        }
        if pressed("reset") {
            return self.reset();
        }
        if pressed("load") {
            self.load_checkpoint();
            return;
        }
        if let Some(away) = &mut self.away {
            let was = away.seated();
            let save = pressed("save");
            away.step(*input);
            // Saved on F6 and on getting out. Allocates, like the yard's checkpoints.
            if save || (was && !away.seated()) {
                let saved = self.saves.checkpoint_away(away, &self.world.story);
                away.notice = (if saved { "hud.saved" } else { "hud.save_failed" }, 180);
            }
            if self.saves.failed() {
                away.notice = ("hud.save_failed", 180);
            }
            return;
        }
        self.simulate(*input);
        if std::mem::take(&mut self.world.checkpoint) {
            self.world.checkpoints += 1;
            let saved = self.saves.checkpoint(&self.world);
            self.world.notice = (if saved { "hud.saved" } else { "hud.save_failed" }, 180);
        }
        if self.saves.failed() {
            self.world.notice = ("hud.save_failed", 180);
        }
    }

    fn simulate(&mut self, input: StepInput) {
        self.world.input = input;
        self.scheduler.step(&mut self.world);
        self.world.steps += 1;
    }

    pub fn place(&self) -> Place {
        self.away.as_ref().map_or(Place::Yard, |a| a.place)
    }

    /// The road or the lake, when the player is there.
    pub fn away(&self) -> Option<&Away> {
        self.away.as_deref()
    }

    /// Builds only the place gone to. The yard stays as it was, unstepped. Allocates.
    pub fn travel(&mut self, place: Place) {
        if place == self.place() {
            return;
        }
        if place == Place::Yard {
            self.away = None;
        } else if let Ok(away) = Away::new(self.content.clone(), place) {
            // The content was checked at load, so a failure here leaves the player where they are.
            self.away = Some(Box::new(away));
        }
    }

    /// Feet of the player, wherever they are.
    pub fn player_position(&self) -> Vec3 {
        self.away.as_ref().map_or(self.world.player.position, |a| a.player.position)
    }

    /// The place as it started.
    pub fn reset(&mut self) {
        if let Some(away) = &mut self.away {
            if let Ok(fresh) = Away::new(self.content.clone(), away.place) {
                **away = fresh;
            }
            return;
        }
        // The content built a world once already, so building it again cannot fail unless the
        // data files changed under the running game; then the old world stays.
        if let Ok(world) = World::new(self.content.clone()) {
            self.world = world;
            self.scheduler = systems::scheduler();
        }
    }

    /// Plays what happened since the last call.
    pub fn sounds(&mut self, audio: &mut Audio, bank: &SoundBank) {
        self.vehicle_loops(audio, bank);
        if let Some(away) = &mut self.away {
            let view = away.camera_view(1.0);
            let (forward, up) = (view.rotation * Vec3::NEG_Z, view.rotation * Vec3::Y);
            let _ = audio.set_listener(view.position.to_array(), forward.to_array(), up.to_array());
            for (sound, at) in away.sounds.drain(..) {
                if let Some(s) = bank.get(sound) {
                    let options = PlayOptions { volume: 0.6, ..Default::default() };
                    let _ = audio.play(s, options.at(at.to_array(), 1.5, 40.0));
                }
            }
            audio.update();
            return;
        }
        let eye = self.world.eye();
        let view = self.world.view();
        // A full queue or a bad value drops the sound; it is counted by the mixer.
        let _ = audio.set_listener(eye.to_array(), (view * Vec3::NEG_Z).to_array(), (view * Vec3::Y).to_array());
        let player = &self.world.player;
        for (sound, at) in self.world.sounds.drain(..) {
            if let Some(s) = bank.get(sound) {
                // The player's own steps are soft while crouched.
                let soft = sound == systems::STEP && at == player.position && player.is_crouching();
                let volume = if soft { 0.2 } else { 0.6 };
                let _ = audio.play(s, PlayOptions { volume, ..Default::default() }.at(at.to_array(), 1.5, 40.0));
            }
        }
        audio.update();
    }

    /// Keeps the engine and skid loops at the gauges of the vehicle; stops them without one running.
    fn vehicle_loops(&mut self, audio: &mut Audio, bank: &SoundBank) {
        let wanted = self.away.as_ref().filter(|a| a.seated()).map(|a| {
            let sounds = match &a.ride {
                Ride::Car(v) => v.sounds(),
                Ride::Boat(v) => v.sounds(),
            };
            let g = a.gauges(1.0);
            let at = a.vehicle_pose(1.0).position().to_array();
            [(sounds.engine, g.engine_volume * 0.5, g.engine_pitch), (sounds.skid, g.slip * 0.35, 1.0)]
                .map(|(sound, volume, pitch)| (sound, volume.clamp(0.0, 1.0), pitch.clamp(0.05, 8.0), at))
        });
        for (i, handle) in self.loops.iter_mut().enumerate() {
            let now = wanted.map(|w| w[i]).filter(|w| w.1 > 0.01);
            let Some((Some(sound), volume, pitch, at)) = now else {
                if let Some(h) = handle.take() {
                    let _ = audio.stop(h);
                }
                continue;
            };
            match handle.filter(|&h| audio.is_playing(h)) {
                Some(h) => {
                    let _ = audio.set_volume(h, volume);
                    let _ = audio.set_pitch(h, pitch);
                    let _ = audio.set_position(h, at);
                }
                None => {
                    let options = PlayOptions { volume, pitch, looping: true, priority: 200, ..Default::default() };
                    *handle = bank.get(usize::from(sound)).and_then(|s| audio.play(s, options.at(at, 4.0, 60.0)).ok());
                }
            }
        }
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
        let dip = if self.camera_dip { w.player.landing_dip(alpha) } else { 0.0 };
        let shake = if self.camera_dip { self.shake(alpha) } else { Vec3::ZERO };
        (feet + Vec3::Y * (w.player.eye_height(alpha) - dip) + shake, w.yaw, w.pitch)
    }

    /// Metres the camera is off its place because of blasts: less with distance, gone with time.
    fn shake(&self, alpha: f32) -> Vec3 {
        let w = &self.world;
        let mut out = Vec3::ZERO;
        for b in &w.booms {
            let t = ((w.steps - b.step) as f32 + alpha - 1.0).max(0.0) / 60.0;
            if t >= b.shake.seconds {
                continue;
            }
            let near = 1.0 / (1.0 + w.player.position.distance(b.position) / 5.0).powi(2);
            let strength = b.shake.strength * near * (1.0 - t / b.shake.seconds);
            out += Vec3::new((t * 83.0).sin(), (t * 109.0).cos(), (t * 71.0).sin()) * strength;
        }
        out.clamp_length_max(0.12)
    }

    /// (position, colour) of the light of each blast still burning.
    pub fn flashes(&self) -> impl Iterator<Item = (Vec3, Vec3)> {
        let w = &self.world;
        w.booms.iter().filter_map(move |b| {
            let left = 1.0 - (w.steps - b.step) as f32 / 60.0 / b.flash.seconds;
            (left > 0.0).then(|| (b.position, Vec3::from(b.flash.color) * b.flash.intensity * left))
        })
    }

    /// `fov_y` is that of the player on foot; a vehicle's cameras have their own.
    pub fn camera(&self, alpha: f32, fov_y: f32, aspect: f32) -> Camera {
        if let Some(away) = &self.away {
            let v = away.camera_view(alpha);
            let fov_y = if away.seated() { v.fov_y } else { fov_y };
            let (forward, up) = (v.rotation * Vec3::NEG_Z, v.rotation * Vec3::Y);
            return Camera::perspective(v.position, v.position + forward, up, fov_y, aspect, 0.05, 250.0);
        }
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
        // Grenades in flight.
        let grenade = w.items[content::GRENADE].node;
        for (_, charge) in w.explosives.iter() {
            let thrown = charge.kind != self.barrel_kind();
            if let Some(body) = charge.body.filter(|_| thrown).and_then(|h| w.bodies.get(h)) {
                let scale = world::node_pose(&self.content.level, grenade).2;
                emit(Draw::Node(grenade), matrix(body.pose_between(alpha)) * Mat4::from_scale(scale));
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

    fn barrel_kind(&self) -> u16 {
        self.content.explosives.id("barrel").expect("checked by Content::load")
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
        let model = self.world.hands_matrix(eye);
        self.world.hands.render(alpha, palette);
        // Between the release and the next one, the hand is empty.
        let thrown = matches!(self.world.toss, world::Toss::Recover(_));
        let held = self.world.current.filter(|&i| !(i == content::GRENADE && thrown)).and_then(|i| {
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

    /// The draw list of the HUD, for a screen of the drawer's own (the pause menu).
    pub fn ui_mut(&mut self) -> &mut Ui<'static> {
        &mut self.ui
    }

    /// The HUD of this frame. `fps` is the drawer's own measurement.
    pub fn draw_ui(&mut self, fps: u32) -> &Ui<'static> {
        if self.away.is_some() {
            return self.draw_away_ui(fps);
        }
        let (w, ui) = (&self.world, &mut self.ui);
        let line = |key: &str| w.story.id(Space::Line, key).map_or("?", |id| w.story.text(id));
        ui.clear();
        ui.crosshair();
        // Not over a running dialogue, which the prompt would overlap.
        if let Some((prompt, _)) = w.prompt.filter(|_| w.story.idle()) {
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
        ui.choices(&choices[..count], w.choice_focus);
        let mut times = [("", 0.0); 7];
        let mut rows = 0;
        for (slot, t) in times.iter_mut().zip(self.scheduler.timings()) {
            *slot = (t.name, (t.last_us / 1000.0) as f32);
            rows += 1;
        }
        ui.timings(fps, &times[..rows]);
        let rows = KEYS.map(|(label, bound)| (line(label), line(bound)));
        // The dialogue's choices stand where the key list does.
        if count == 0 {
            ui.keys(line("keys.title"), &rows);
        }
        // A blade has nothing to count.
        let counted =
            |i: usize| i == content::GRENADE || w.weapons[i].ammo() > 0 || w.weapons[i].reserve() > 0 || i != 1;
        if let Some(i) = w.current.filter(|&i| counted(i)) {
            let mut buffer = [0u8; 32];
            let mut out = &mut buffer[..];
            let weapon = &w.weapons[i];
            let written = {
                use std::io::Write as _;
                let _ = if i == content::GRENADE {
                    write!(out, "{}", w.grenades)
                } else {
                    write!(out, "{} / {}", weapon.ammo(), weapon.reserve())
                };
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

    fn draw_away_ui(&mut self, fps: u32) -> &Ui<'static> {
        let (story, ui) = (&self.world.story, &mut self.ui);
        let line = |key: &str| story.id(Space::Line, key).map_or("?", |id| story.text(id));
        ui.clear();
        let Some(a) = &self.away else { return ui };
        let seated = a.seated();
        if !seated {
            ui.crosshair();
            if a.can_enter() {
                let key = if a.place == Place::Road { "prompt.car_in" } else { "prompt.boat_in" };
                ui.prompt(line(key), 0.0);
            }
        }
        ui.timings(fps, &[]);
        let keys = if seated { &DRIVE_KEYS[..] } else { &FOOT_KEYS[..] };
        let mut rows = [("", ""); 10];
        for (row, &(label, bound)) in rows.iter_mut().zip(keys) {
            *row = (line(label), line(bound));
        }
        ui.keys(line("keys.title"), &rows[..keys.len()]);
        let safe = ui.safe();
        if seated {
            let mut buffer = [0u8; 32];
            let mut out = &mut buffer[..];
            let written = {
                use std::io::Write as _;
                let _ = write!(out, "{:.0} km/h", a.gauges(1.0).speed_kmh());
                32 - out.len()
            };
            let corner = Rect(safe.0 + safe.2 - 300.0, safe.1 + safe.3 - 60.0, 300.0, 60.0);
            ui.text(corner, std::str::from_utf8(&buffer[..written]).unwrap_or(""), Size::Subtitle, Align::Right, WHITE);
        }
        if a.notice.1 > 0 {
            let left = Rect(safe.0, safe.1 + safe.3 - 60.0, 600.0, 60.0);
            ui.text(left, line(a.notice.0), Size::Body, Align::Left, WHITE);
        }
        ui
    }

    /// All simulation state as text; floats print exactly. Allocates; for tests.
    pub fn snapshot(&mut self) -> String {
        if let Some(away) = &self.away {
            return away.snapshot();
        }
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
        let _ = writeln!(out, "grenades {} {:?}", w.grenades, w.toss);
        let _ = writeln!(out, "explosives {}", serde_json::to_string(&w.explosives.save()).unwrap_or_default());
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

/// (label, binding) in the language table.
const KEYS: [(&str, &str); 12] = [
    ("keys.move", "keys.move.key"),
    ("keys.run", "keys.run.key"),
    ("keys.jump", "keys.jump.key"),
    ("keys.crouch", "keys.crouch.key"),
    ("keys.use", "keys.use.key"),
    ("keys.fire", "keys.fire.key"),
    ("keys.reload", "keys.reload.key"),
    ("keys.drop", "keys.drop.key"),
    ("keys.slot", "keys.slot.key"),
    ("keys.wheel", "keys.wheel.key"),
    ("keys.load", "keys.load.key"),
    ("keys.reset", "keys.reset.key"),
];

const FOOT_KEYS: [(&str, &str); 9] = [
    ("keys.move", "keys.move.key"),
    ("keys.run", "keys.run.key"),
    ("keys.jump", "keys.jump.key"),
    ("keys.crouch", "keys.crouch.key"),
    ("keys.use", "keys.use.key"),
    ("keys.save", "keys.save.key"),
    ("keys.load", "keys.load.key"),
    ("keys.reset", "keys.reset.key"),
    ("keys.place", "keys.place.key"),
];
const DRIVE_KEYS: [(&str, &str); 9] = [
    ("keys.gas", "keys.gas.key"),
    ("keys.steer", "keys.steer.key"),
    ("keys.handbrake", "keys.handbrake.key"),
    ("keys.camera", "keys.camera.key"),
    ("keys.leave", "keys.leave.key"),
    ("keys.save", "keys.save.key"),
    ("keys.load", "keys.load.key"),
    ("keys.reset", "keys.reset.key"),
    ("keys.place", "keys.place.key"),
];
