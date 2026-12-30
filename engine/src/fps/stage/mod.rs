//! One level of a first-person game and everything that happens in it: player, items, throws, blasts, breaking
//! things, people, story, particles and sounds. Built from a folder of data files and a folder of packages, stepped
//! by [`Stage::step`]. What a name in the level or in a file does is in `docs/ai/fps.md`.

mod content;
mod draw;
mod save;
mod step;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;

use super::level::{self, Prop, fail, node_bounds, node_hull, node_pose, prop, spawn, spawn_pose};
use super::people::{self, Person};
use super::{Booms, Cues, Toss, Walker, hands};
use crate::anim::{AnimEvent, Palette, Player};
use crate::audio::VoiceHandle;
use crate::combat::{ActionDef, Ballistics, Damage, Death, Explosives, Health, Melee, Weapon};
use crate::core::error::Errors;
use crate::core::event::EventQueue;
use crate::core::input::StepInput;
use crate::core::names::closest;
use crate::core::pool::{Handle, WhenFull};
use crate::core::system::Scheduler;
use crate::fracture::Fractures;
use crate::npc::{NpcSet, Npcs};
use crate::particles::Particles;
use crate::physics::{
    Bodies, BodiesConfig, BodyDesc, Impact, Joint, Layers, Material, Radians, Scene, Shape, StaticWorld, SurfaceId,
};
use crate::story::{Space, Story, StoryEvent};

pub use content::{Content, EVENTS, EffectSet, KINDS, NOISES, Slot};
pub use save::{Saved, StageSave};

/// Layer of the unseen `barrier` solids around a level. Shots and blades pass them.
const BARRIER: Layers = Layers(1 << 1);
const STRIKABLE: Layers = Layers(!BARRIER.0);
/// What a thrown thing is made of, for its bounce.
const THROWN: SurfaceId = SurfaceId(1);
/// Charges at a time besides those that stand in the level.
const SPARE_CHARGES: usize = 8;

/// `data/stage.ron`. Everything has a default; so has the file.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StageDef {
    /// Model of the level.
    pub level: String,
    /// More models for the game to draw itself: [`Models::more`](super::Models::more).
    pub models: Vec<String>,
    /// Metres per second.
    pub walk_speed: f32,
    pub run_speed: f32,
    /// Of the player. 0: nothing hurts them.
    pub health: f32,
    /// How far the player can reach, metres.
    pub reach: f32,
    /// Item names in the order of the keys `slot1`, `slot2` and so on; by name when empty.
    pub slots: Vec<String>,
    /// What the spawns of the level are.
    pub props: Vec<PropDef>,
    /// Moves the hands from where the model has them, in view space.
    pub hands_at: [f32; 3],
    /// End of the barrel in the space of the hand socket.
    pub muzzle: [f32; 3],
    pub throw: ThrowDef,
    /// Mirrors by material name of the level: (reflectance, roughness, distortion), see `render::Mirror`.
    pub mirrors: std::collections::BTreeMap<String, (f32, f32, f32)>,
    /// Shows frame rate and the time of the systems.
    pub timings: bool,
    /// Who made the game: on the pause menu's Credits screen and at the end of the game.
    pub credits: CreditsDef,
    /// Story event that ends the game: once its subtitle is over, the end screen is up and the stage stands still.
    /// Empty: the game has no end.
    pub end_event: String,
}

/// Names shown with "Made with Story Engine". An empty one is left out.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CreditsDef {
    /// Name of the game.
    pub game: String,
    pub author: String,
}

/// How far a thrown item flies.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThrowDef {
    /// Metres per second along the view, and up on top of it.
    pub speed: f32,
    pub loft: f32,
    /// Steps from the release to the next throw: the rest of the clip.
    pub recover: u8,
}

impl Default for ThrowDef {
    fn default() -> Self {
        ThrowDef { speed: 11.0, loft: 1.5, recover: 18 }
    }
}

/// A kind of thing in the level: every spawn called `name`, or `name_` and more. One with the name of an explosive
/// file goes off like one.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropDef {
    pub name: String,
    #[serde(rename = "as")]
    pub kind: PropKind,
    /// Kilograms per cubic metre of the box around it.
    #[serde(default = "hundred")]
    pub density: f32,
}

impl PropDef {
    /// Whether the spawn is of this kind.
    fn is(&self, spawn: &str) -> bool {
        spawn.strip_prefix(&*self.name).is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
    }
}

fn hundred() -> f32 {
    100.0
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub enum PropKind {
    /// Falls and is pushed; the player can lift it.
    Carry,
    /// Falls and is pushed.
    Loose,
    /// A sphere that rolls.
    Ball,
    /// Hung on its low-x edge, opening this many degrees.
    Door(f32),
    /// Stays where it is until the game moves it with `Bodies::move_kinematic`.
    Still,
}

impl Default for StageDef {
    fn default() -> Self {
        let prop = |name: &str, kind| PropDef { name: name.into(), kind, density: hundred() };
        StageDef {
            level: "level".into(),
            models: Vec::new(),
            walk_speed: 3.3,
            run_speed: 5.5,
            health: 100.0,
            reach: 2.6,
            slots: Vec::new(),
            props: vec![
                prop("crate", PropKind::Carry),
                prop("ball", PropKind::Ball),
                prop("door", PropKind::Door(100.0)),
            ],
            hands_at: [0.0, -0.08, -0.16],
            muzzle: [0.0, 0.05, -0.185],
            throw: ThrowDef::default(),
            mirrors: Default::default(),
            timings: false,
            credits: CreditsDef::default(),
            end_event: String::new(),
        }
    }
}

/// A thing of the level that moves or can be used.
pub struct StageProp {
    /// Its spawn, such as `crate_01`.
    pub name: String,
    pub kind: PropKind,
    pub prop: Prop,
    /// Of a door.
    pub hinge: Option<Handle<Joint>>,
    pub open: bool,
    interactable: Option<u16>,
}

/// What the player looks at, uses or hits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    /// Index into `Stage::props`.
    Prop(usize),
    /// Slot.
    Item(usize),
    /// Index in `Stage::npcs`.
    Npc(usize),
}

/// What a step did that the game may care about. [`Game`](super::Game) passes them to its rules after the step.
#[derive(Clone, Copy, Debug)]
pub enum Happened {
    /// Interactable id of the story, and what stands behind it.
    Interacted(u16, Option<Thing>),
    /// A prop was hit.
    Hit(usize, Damage),
    /// Event id of the story: from a story file, a breaking thing or an item.
    Event(u16),
    Died,
}

pub struct Stage {
    pub content: Arc<Content>,
    pub input: StepInput,
    pub steps: u64,
    pub statics: StaticWorld,
    pub bodies: Bodies,
    pub impacts: EventQueue<Impact>,
    /// The player and their look.
    pub walker: Walker,
    pub health: Health,
    pub props: Vec<StageProp>,
    /// By slot; without a body while carried.
    pub items: Vec<Prop>,
    /// What `items` collide with, for the sweep of a drop.
    item_shapes: Vec<Shape>,
    item_interactables: Vec<Option<u16>>,
    pub owned: Vec<bool>,
    pub explosives: Explosives,
    /// How many are left of each thrown item, in slot order.
    pub stock: Vec<u8>,
    pub toss: Toss,
    pub booms: Booms,
    /// Slot in hand, and the one asked for.
    pub current: Option<usize>,
    pub wanted: Option<usize>,
    pub weapons: Vec<Weapon>,
    /// Index into `props`.
    pub carried: Option<usize>,
    pub ballistics: Ballistics,
    melee: Vec<Melee>,
    pub damage: EventQueue<Damage>,
    pub deaths: EventQueue<Death>,
    pub fractures: Fractures,
    /// Level node of each breakable, in registration order.
    pub breakables: Vec<u32>,
    /// Their events of a step stay until the next one.
    pub npcs: Npcs,
    pub actors: Vec<Person>,
    npc_interactables: Vec<Option<u16>>,
    pub hands: Option<Player>,
    palette: Palette,
    anim_events: EventQueue<AnimEvent>,
    /// Footstep markers of people's clips.
    people_events: EventQueue<AnimEvent>,
    pub story: Story,
    story_events: Vec<StoryEvent>,
    put_down: Option<u16>,
    /// (line, reason why it cannot be used) of what the player looks at.
    pub prompt: Option<(u16, Option<u16>)>,
    pub choices: usize,
    /// The choice the wheel stands on; `use` takes it.
    pub choice_focus: usize,
    pub particles: Particles<'static>,
    /// Muzzle flash, simulated in the space of the hand socket so it stays on the gun while hands and player move.
    flash: Particles<'static>,
    /// (sound, position) of this and earlier steps not yet played.
    pub sounds: Cues,
    /// The line spoken last, not yet played.
    voice: Option<u16>,
    /// The line being spoken, and whether to end it.
    speaking: Option<VoiceHandle>,
    hush: bool,
    /// Set by the story, or by the game to save after this step.
    pub checkpoint: bool,
    pub checkpoints: u32,
    /// Line key and steps left on screen.
    pub notice: (&'static str, u32),
    /// Where the story put the camera.
    pub camera: Option<Mat4>,
    /// How black the screen is (0..=1), where that goes to and by how much a step.
    pub fade: (f32, f32, f32),
    /// Line of the thing inspected.
    pub inspected: Option<u16>,
    pub happened: EventQueue<Happened>,
    /// The camera sinks a little on landing and shakes with blasts. Drawing only.
    pub camera_effects: bool,
    /// Away only during a step.
    scheduler: Option<Scheduler<Stage>>,
}

impl Stage {
    /// `data` holds `input.ron`, `story/` and what else the game has; `paks` the packages of its models, written by
    /// `story_engine_pack::cached_dir`. The error has every problem found.
    pub fn load(data: &Path, paks: &Path) -> Result<Stage, Errors> {
        Stage::new(Arc::new(Content::load(data, paks)?))
    }

    /// The level as it starts. Reads story and NPCs again.
    pub fn new(content: Arc<Content>) -> Result<Stage, Errors> {
        let (level, def) = (&content.level, &content.def);
        let mut bodies = Bodies::new(BodiesConfig { bodies: 256, contacts: 2048, ..BodiesConfig::default() });
        let statics = level::statics(level, BARRIER)?;
        let mut story = Story::load_dir(content.data.join("story"))?;
        story.warnings().iter().for_each(|w| eprintln!("{w}"));
        for (own, &sound) in content.story_sounds.iter().enumerate() {
            story.set_sound_seconds(own as u16, content.sounds.seconds(sound));
        }
        let find = |names: &[&str]| names.iter().find_map(|n| story.id(Space::Interactable, n));

        // The order of the bodies is part of a save: props as listed, items, breakables, people.
        let (feet, yaw) = spawn_pose(level, "player")?;
        let mut walker = Walker::new(feet, def.walk_speed, def.run_speed, &mut bodies)?;
        walker.yaw = yaw;
        bodies.set_material(THROWN, Material { friction: 0.7, bounce: 0.45 });

        let names = level::spawns(level);
        let mut places = Vec::new();
        for def in &def.props {
            let mut own: Vec<&str> = names.iter().map(|s| s.0).filter(|n| def.is(n)).collect();
            own.sort_unstable();
            places.extend(own.into_iter().map(|name| (name, def)));
        }
        let charges = places.iter().filter(|(_, d)| content.explosives.id(&d.name).is_some()).count();
        let mut explosives = Explosives::new(content.explosives.clone(), (charges + SPARE_CHARGES).max(16));
        // Blasts go through the barrier, as shots do.
        explosives.layers = STRIKABLE;
        let mut props = Vec::new();
        for (name, def) in places {
            let (prop, hinge) = stage_prop(level, &mut bodies, name, def)?;
            if let (Some(kind), Some(body)) = (content.explosives.id(&def.name), prop.body)
                && explosives.place(kind, &bodies, body).is_none()
            {
                return Err(fail(name, "no free charge", "fewer explosives in the level").into());
            }
            let interactable = find(&[name, &def.name]);
            props.push(StageProp { name: name.into(), kind: def.kind, prop, hinge, open: false, interactable });
        }
        let node = |s: &Slot| format!("item_{}", content.item_model(s));
        let items =
            content.slots.iter().map(|s| prop(level, &mut bodies, &node(s), 400.0)).collect::<Result<Vec<_>, _>>()?;
        let item_shapes = items.iter().map(|p| node_hull(level, p.node)).collect::<Result<Vec<_>, _>>()?;
        let item_interactables = content.slots.iter().map(|s| find(&[&content.items[s.item].name])).collect();
        let (fractures, breakables) = level::breakables(level, &mut bodies, 64)?;

        let folder = content.data.join("npcs");
        let set = content.with_names(|names| match folder.exists() {
            true => NpcSet::load_dir(&folder, names, &level::spawns(level)),
            false => NpcSet::parse("(points: [])", &[], names, &[]),
        })?;
        let npc_interactables: Vec<_> = set.names().map(|n| find(&[n, n.strip_prefix("npc_").unwrap_or(n)])).collect();
        let mut npcs = Npcs::new(set, &mut bodies)?;
        npcs.log = false;
        npcs.bind(&story)?;
        npcs.check(Scene { world: &statics, moving: bodies.colliders() })?;
        let actors = people::people(&npcs, &content.people)?;

        let mut melee = Vec::new();
        for slot in &content.slots {
            if let ActionDef::Melee(blade) = content.items[slot.item].action {
                let mut blade = Melee::new(blade)?;
                blade.layers = STRIKABLE;
                melee.push(blade);
            }
        }
        let mut ballistics = Ballistics::new(5);
        ballistics.layers = STRIKABLE;
        let slots = content.slots.len();
        let put_down = find(&["carried"]);
        let stage = Stage {
            input: StepInput::default(),
            steps: 0,
            statics,
            impacts: EventQueue::new(128, WhenFull::RecycleOldest),
            walker,
            health: Health::new(def.health, 0.0),
            props,
            items,
            item_shapes,
            item_interactables,
            owned: vec![false; slots],
            explosives,
            stock: content.slots.iter().filter_map(|s| s.thrown).map(|t| t.stack).collect(),
            toss: Toss::Ready,
            booms: Booms::new(16),
            current: None,
            wanted: None,
            weapons: (0..slots).map(|i| Weapon::new(content.item(i), 17 + i as u64)).collect(),
            carried: None,
            ballistics,
            melee,
            // Room for 8 blasts times the bodies in reach, and the weapons.
            damage: EventQueue::new(1024, WhenFull::Reject),
            deaths: EventQueue::new(16, WhenFull::RecycleOldest),
            fractures,
            breakables,
            npcs,
            actors,
            npc_interactables,
            hands: content.hands.as_ref().and_then(|h| h.character.action("idle")).map(|idle| Player::new(100, idle)),
            palette: Palette::default(),
            anim_events: EventQueue::new(64, WhenFull::RecycleOldest),
            people_events: EventQueue::new(8, WhenFull::Skip),
            story_events: Vec::with_capacity(256),
            put_down,
            prompt: None,
            choices: 0,
            choice_focus: 0,
            particles: Particles::default(),
            flash: Particles::default(),
            sounds: Cues::default(),
            voice: None,
            speaking: None,
            hush: false,
            checkpoint: false,
            checkpoints: 0,
            notice: ("", 0),
            camera: None,
            fade: (0.0, 0.0, 0.0),
            inspected: None,
            happened: EventQueue::new(256, WhenFull::RecycleOldest),
            camera_effects: true,
            scheduler: Some(step::scheduler()),
            bodies,
            story,
            content,
        };
        stage.check()?;
        Ok(stage)
    }

    /// Names that lead nowhere: they would only show as a thing that cannot be used, or an event nobody hears.
    fn check(&self) -> Result<(), Errors> {
        let mut errors = Vec::new();
        let used = |id: u16| {
            self.put_down == Some(id)
                || self.props.iter().any(|p| p.interactable == Some(id))
                || self.item_interactables.iter().chain(&self.npc_interactables).any(|&i| i == Some(id))
        };
        let things = || {
            let props = self.props.iter().map(|p| p.name.as_str());
            let kinds = self.content.def.props.iter().map(|p| p.name.as_str());
            let items = self.content.items.all().iter().map(|i| i.name.as_str());
            props.chain(kinds).chain(items).chain(["carried"])
        };
        let mut id = 0;
        while let Some(name) = self.story.names(Space::Interactable).get(usize::from(id)) {
            if !used(id) {
                let what = format!("interactable `{name}` is no prop, item or npc");
                errors.push(fail("story", what, closest(name, things())));
            }
            id += 1;
        }
        let lift = self.props.iter().any(|p| p.kind == PropKind::Carry && p.interactable.is_some());
        if lift && self.put_down.is_none() {
            errors.push(fail("story", "no interactable `carried`", "one with the prompt for putting a thing down"));
        }
        let events = self.story.names(Space::Event);
        let level = &self.content.level;
        for b in level.breakables.iter().filter(|b| b.event != crate::package::NONE) {
            let name = level.name(b.event);
            if !events.iter().any(|e| **e == *name) {
                let node = level.name(level.nodes[b.node as usize].name);
                let hint = closest(name, events.iter().map(|n| &**n));
                let what = format!("break_event `{name}` is not in `events` of the story");
                errors.push(fail(format!("`{node}`"), what, hint));
            }
        }
        let actions = crate::fps::hands::SLOTS.iter().take(self.items.len());
        let missing = |kind: &str, name: &str, known: &[String]| {
            fail("input.ron", format!("no {kind} `{name}`"), closest(name, known.iter().map(|n| &**n)))
        };
        for name in ACTIONS.iter().chain(actions) {
            if self.content.map.action(name).is_none() {
                errors.push(missing("action", name, self.content.map.action_names()));
            }
        }
        for name in AXES {
            if self.content.map.axis(name).is_none() {
                errors.push(missing("axis", name, self.content.map.axis_names()));
            }
        }
        for key in LINES {
            if self.story.id(Space::Line, key).is_none() {
                let hint = closest(key, self.story.names(Space::Line).iter().map(|n| &**n));
                errors.push(fail("story/lang", format!("no line `{key}`"), hint));
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(errors.into()) }
    }

    /// The level as it started. On an error (a data file changed and is wrong now) the stage stays as it is.
    pub fn reset(&mut self) -> Result<(), Errors> {
        let mut fresh = Stage::new(self.content.clone())?;
        fresh.keep(self);
        *self = fresh;
        Ok(())
    }

    /// What is not of the level: the player's settings and the line being spoken, which stops.
    fn keep(&mut self, old: &Stage) {
        self.camera_effects = old.camera_effects;
        self.story.hold_to_press = old.story.hold_to_press;
        self.speaking = old.speaking;
        self.hush = true;
    }

    pub fn eye(&self) -> Vec3 {
        self.walker.eye()
    }

    pub fn view(&self) -> Quat {
        self.walker.view()
    }

    /// Slot of an item. The error names the closest one there is.
    pub fn slot(&self, item: &str) -> Result<usize, Errors> {
        let names = || self.content.slots.iter().map(|s| self.content.items[s.item].name.as_str());
        Ok(names()
            .position(|n| n == item)
            .ok_or_else(|| fail("item", format!("no item `{item}`"), closest(item, names())))?)
    }

    /// Index into `props` of the thing at this spawn. The error names the closest one there is.
    pub fn prop(&self, name: &str) -> Result<usize, Errors> {
        let names = || self.props.iter().map(|p| p.name.as_str());
        Ok(names()
            .position(|n| n == name)
            .ok_or_else(|| fail("prop", format!("no prop `{name}`"), closest(name, names())))?)
    }

    /// Event id of the story, for [`raise`](Self::raise). The error names the closest one there is.
    pub fn event(&self, name: &str) -> Result<u16, Errors> {
        let names = || self.story.names(Space::Event).iter().map(|n| &**n);
        let id = self.story.id(Space::Event, name);
        Ok(id.ok_or_else(|| fail("event", format!("no event `{name}`"), closest(name, names())))?)
    }

    /// Plays a sound of [`Content::sounds`] at a place.
    pub fn sound(&mut self, sound: u16, at: Vec3) {
        self.sounds.push(sound, at);
    }

    /// Starts an effect of [`Content::effects`]. Without a free place it is dropped.
    pub fn effect(&mut self, effect: u16, at: Vec3) {
        let _ = self.particles.start(self.content.effects.get(effect), at, self.steps);
    }

    /// Shows a line of the story's language, by key, for `seconds`.
    pub fn show(&mut self, line: &'static str, seconds: f32) {
        self.notice = (line, (seconds * 60.0) as u32);
    }

    /// Puts an item into the player's hands, as picking it up does.
    pub fn give(&mut self, slot: usize) {
        if let Some(h) = self.items[slot].body.take() {
            self.bodies.despawn(h);
            self.owned[slot] = true;
            self.wanted = Some(slot);
        }
    }

    pub fn scheduler(&self) -> &Scheduler<Stage> {
        self.scheduler.as_ref().expect("back after every step")
    }

    /// The hands' model matrix for an eye there. What is drawn and what a blade sweeps.
    pub fn hands_matrix(&self, eye: Vec3) -> Mat4 {
        let armature = self.content.hands.as_ref().map_or(Mat4::IDENTITY, |h| h.armature);
        hands::matrix(eye, self.view(), self.content.def.hands_at.into(), armature)
    }

    /// All simulation state as text; floats print exactly. Two runs are the same when this is. Allocates; for tests.
    pub fn snapshot(&mut self) -> String {
        let mut out = serde_json::to_string(&self.save()).unwrap_or_default();
        for (h, b) in self.bodies.iter() {
            let _ = write!(out, "\nbody {h:?} {:?} {:?} {:?} {}", b.pose(), b.velocity(), b.spin(), b.is_asleep());
        }
        let _ = write!(out, "\nstory {}", serde_json::to_string(&self.story.save()).unwrap_or_default());
        let camera = step::camera(self.eye(), self.view());
        let batches = self.particles.pack(&camera, 1.0);
        for i in batches.alpha.iter().chain(batches.additive) {
            let _ = write!(out, "\nparticle {:?} {:?} {:?}", i.position, i.size, i.colour);
        }
        out
    }
}

/// Input the stage reads. `skip` (past a sequence of the story) is the only one it does without.
const ACTIONS: [&str; 9] = ["run", "jump", "crouch", "use", "fire", "reload", "drop", "next_item", "previous_item"];
const AXES: [&str; 6] = ["move_x", "move_y", "look_x", "look_y", "stick_x", "stick_y"];
const LINES: [&str; 4] = ["hud.saved", "hud.save_failed", "hud.loaded", "hud.load_failed"];

fn stage_prop(
    level: &crate::package::Package,
    bodies: &mut Bodies,
    name: &str,
    def: &PropDef,
) -> Result<(Prop, Option<Handle<Joint>>), Errors> {
    let node = spawn(level, name)?.node;
    Ok(match def.kind {
        PropKind::Carry | PropKind::Loose => (prop(level, bodies, name, def.density)?, None),
        PropKind::Ball => {
            let mut ball = prop(level, bodies, name, def.density)?;
            // The box goes again: saves of earlier versions hold the handle of the second body.
            if let Some(h) = ball.body.take() {
                bodies.despawn(h);
            }
            let (min, max) = node_bounds(level, node)?;
            let shape = Shape::sphere((max - min).max_element() * 0.5)?;
            ball.desc = BodyDesc::dynamic(shape, def.density, node_pose(level, node).0)?;
            ball.body = bodies.spawn(&ball.desc);
            (ball, None)
        }
        PropKind::Door(degrees) => {
            let (door, hinge) = level::door(level, bodies, name, Radians::from_degrees(degrees))?;
            (door, Some(hinge))
        }
        PropKind::Still => {
            let desc = BodyDesc::kinematic(node_hull(level, node)?, node_pose(level, node).0);
            let body = bodies.spawn(&desc).ok_or_else(|| fail(name, "no free body", "fewer things in the level"))?;
            (Prop { node, body: Some(body), desc }, None)
        }
    })
}
