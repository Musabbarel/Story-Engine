//! The state machine and movement of all NPCs.

use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use super::data::*;
use super::{MAX_NPCS, MAX_POINTS, NPC_LAYER, SOLID, nav};
use crate::combat::{Damage, Death, Health, Outcome};
use crate::core::error::{self, EngineError, Errors};
use crate::core::event::EventQueue;
use crate::core::names::closest;
use crate::core::pool::{Handle, WhenFull, refill, remake};
use crate::physics::{
    Bodies, Body, Character, CharacterConfig, CharacterInput, ObjectId, Overlap, Pose, Scene, Shape, StaticWorld,
};
use crate::story::{Space, Story, StoryEvent};

/// Steps without 0.2 m of progress before an NPC counts as stuck.
const STUCK_STEPS: u32 = 90;
const PROGRESS: f32 = 0.2;
/// Radians per second.
const TURN_RATE: f32 = 5.0;
/// Turn on the spot first when the goal is further round than this.
const TURN_IN_PLACE: f32 = 1.8;
/// Beyond this from the camera, or behind it beyond `UNSEEN`, an NPC runs at 10 Hz.
const FAR: f32 = 30.0;
const UNSEEN: f32 = 10.0;
/// Steps between two looks of one NPC (5 Hz).
const SIGHT_EVERY: u64 = 12;
const FLEE_SAFE: f32 = 20.0;
const EYE: f32 = 1.6;
/// Steps of one look-and-glance-away cycle, and the looking part of it.
const LOOK_CYCLE: u32 = 300;
const LOOK_FOR: u32 = 180;
/// Steps an NPC waits after finding no way, and passes through the others when crowded.
const RETRY_WAIT: u32 = 180;
const GHOST: u32 = 120;
/// Upper bounds a save is checked against.
const MAX_STEP: u64 = 1 << 53;
const MAX_DIALOGUE: u32 = 64;
const MAX_COORDINATE: f32 = 1e7;
const MAX_SPEED: f32 = 1e6;
/// Seconds; the longest reaction, waypoint wait and attack pause the data allows.
const MAX_REACT: f32 = 60.0;
const MAX_WAIT: f32 = 3600.0;
/// A ray that stops this close to the player, sideways, has reached the player's own body.
const PLAYER_REACH: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Player,
    Npc(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Idle,
    Route,
    /// Walk to a point, then idle.
    GoTo(u8),
    Talk(Target),
    /// Play an action; `left` steps remain.
    React {
        action: u16,
        left: u32,
    },
    Follow(Target),
    Flee(Target),
    Attack(Target),
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcEvent {
    Arrived {
        npc: usize,
        point: u8,
    },
    RouteDone {
        npc: usize,
    },
    /// No way to the point. The NPC waits 3 s and tries again.
    Unreachable {
        npc: usize,
        point: u8,
    },
    Stuck {
        npc: usize,
    },
    Saw {
        npc: usize,
    },
    Heard {
        npc: usize,
        noise: u16,
    },
    Died {
        npc: usize,
    },
}

/// What the game tells the NPCs each step.
#[derive(Clone, Copy, Debug, Default)]
pub struct NpcInput {
    /// Feet of the player.
    pub player: Vec3,
    /// Camera position and unit view direction. They decide who runs at 10 Hz.
    pub view: Vec3,
    pub view_dir: Vec3,
}

/// What to show for one NPC.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Anim {
    /// Index for `Npcs::action_name`.
    pub action: u16,
    /// Playback speed factor that matches the feet to the ground.
    pub rate: f32,
    /// Heading: 0 faces -Z, positive turns left.
    pub yaw: f32,
    /// Direction from the head to whom it looks at, in character space, for `anim::LookAt`.
    pub look: Option<Vec3>,
    /// True on the step an attacking NPC presses use. Pass it to `WeaponInput::use_pressed`.
    pub attack: bool,
}

/// Everything about one NPC that a save keeps, except position and health.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Mind {
    state: State,
    /// Where `Talk` and `React` return to.
    resume: State,
    /// Talk partner to go back to when the running `React` ends.
    talked: Option<Target>,
    yaw: f32,
    route: u8,
    backwards: bool,
    wait: u32,
    /// Heading to take while standing.
    face: Option<f32>,
    path: Vec<u8>,
    next: u8,
    /// Links this NPC gave up on.
    avoid: [(u8, u8); 4],
    avoided: u8,
    /// Smallest distance to the next point so far, and steps since it improved.
    best: f32,
    stale: u32,
    stuck: u8,
    /// Steps during which other NPCs are not avoided.
    ghost: u32,
    cooldown: u32,
    seen: bool,
    look_for: u32,
}

struct Npc {
    /// Its body in `Bodies` is despawned while it is dead.
    body: Character,
    config: CharacterConfig,
    mind: Mind,
    health: Option<Health>,
    /// For visibility sweeps.
    probe: Shape,
    /// Body without the part below step height, for the 10 Hz move.
    raised: Shape,
    anim: Anim,
    speed: f32,
    /// Its body was despawned by someone else.
    lost: bool,
}

#[derive(Default)]
struct Binding {
    /// Story id to our index.
    points: Vec<u8>,
    actors: Vec<Option<usize>>,
    anims: Vec<String>,
    /// `<npc>_arrived`.
    arrived: Vec<Option<u16>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
struct SavedNpc {
    name: String,
    position: [f32; 3],
    mind: Mind,
    health: Option<f32>,
    // Added later: the defaults keep older saves loading.
    #[serde(default)]
    velocity: [f32; 3],
    #[serde(default)]
    airborne: bool,
    #[serde(default)]
    speed: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NpcsSave {
    step: u64,
    points: Vec<String>,
    /// One `u128` per point, as two halves: RON has no `u128`.
    blocked: Vec<[u64; 2]>,
    npcs: Vec<SavedNpc>,
    /// Dialogues running, one inside the other.
    #[serde(default)]
    dialogue: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NpcsBodiesSave {
    state: NpcsSave,
    actors: Vec<(Handle<Body>, crate::physics::CharacterSave, Anim, bool)>,
    arrived: u16,
}

pub struct Npcs {
    set: NpcSet,
    npcs: Vec<Npc>,
    /// Links closed by the game, both directions.
    blocked: Vec<u128>,
    step: u64,
    story: Binding,
    /// NPCs that arrived in the last step, one bit each.
    arrived: u16,
    dialogue: u32,
    deaths: EventQueue<Death>,
    /// Drain it, or let it recycle.
    pub events: EventQueue<NpcEvent>,
    /// Print one `E1060` line to stderr when an NPC is stuck.
    pub log: bool,
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

fn heading(d: Vec3) -> f32 {
    (-d.x).atan2(-d.z)
}

fn forward(yaw: f32) -> Vec3 {
    Vec3::new(-yaw.sin(), 0.0, -yaw.cos())
}

fn wrap_angle(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

/// What the state wants from the body this step.
#[derive(Default)]
struct Want {
    /// Where to walk, and whether to stop exactly there.
    to: Option<(Vec3, bool)>,
    run: bool,
    face: Option<f32>,
    attack: bool,
}

impl Npcs {
    /// Takes one kinematic body per NPC in `bodies`.
    pub fn new(set: NpcSet, bodies: &mut Bodies) -> Result<Self, EngineError> {
        let mut npcs = Vec::with_capacity(set.defs.len());
        for d in &set.defs {
            let config = CharacterConfig {
                radius: d.radius,
                height: d.height,
                crouch_height: d.height,
                walk_speed: d.run_speed,
                crouch_speed: d.run_speed,
                layers: NPC_LAYER,
                collides_with: SOLID,
                ..CharacterConfig::default()
            };
            let body = Character::new(config, set.points[usize::from(d.start)].1, bodies)?;
            let state = if d.stops.is_empty() { State::Idle } else { State::Route };
            npcs.push(Npc {
                mind: Mind {
                    state,
                    resume: state,
                    yaw: d.face,
                    path: Vec::with_capacity(MAX_POINTS + 1),
                    best: f32::MAX,
                    ..Mind::default()
                },
                health: d.health.map(|h| Health::new(h, 0.0)),
                probe: Shape::sphere(d.radius * 0.9)?,
                raised: Shape::capsule(d.radius, (d.height - config.step_height).max(2.0 * d.radius))?,
                anim: Anim { yaw: d.face, rate: 1.0, ..Anim::default() },
                speed: 0.0,
                lost: false,
                body,
                config,
            });
        }
        let blocked = vec![0; set.points.len()];
        Ok(Self {
            set,
            npcs,
            blocked,
            step: 0,
            story: Binding::default(),
            arrived: 0,
            dialogue: 0,
            deaths: EventQueue::new(MAX_NPCS, WhenFull::RecycleOldest),
            events: EventQueue::new(64, WhenFull::RecycleOldest),
            log: true,
        })
    }

    // ------------------------------------------------------------ queries

    pub fn len(&self) -> usize {
        self.npcs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.npcs.is_empty()
    }
    pub fn id(&self, name: &str) -> Option<usize> {
        self.set.defs.iter().position(|d| d.name == name)
    }
    pub fn point(&self, name: &str) -> Option<u8> {
        self.set.points.iter().position(|p| p.0 == name).map(|i| i as u8)
    }
    pub fn position(&self, npc: usize) -> Vec3 {
        self.npcs[npc].body.position
    }
    pub fn state(&self, npc: usize) -> State {
        self.npcs[npc].mind.state
    }
    pub fn anim(&self, npc: usize) -> Anim {
        self.npcs[npc].anim
    }
    /// Whom an attack of this step is meant for and the health it takes. The caller decides whether it reaches.
    pub fn strike(&self, npc: usize) -> Option<(Target, f32)> {
        let State::Attack(target) = self.state(npc) else { return None };
        self.set.defs[npc].attack.filter(|_| self.anim(npc).attack).map(|a| (target, a.damage))
    }
    /// The animation action of the character to play.
    pub fn action_name(&self, npc: usize, action: u16) -> &str {
        &self.set.defs[npc].actions[usize::from(action)].0
    }
    /// Index into the `Names::characters` given at load.
    pub fn character(&self, npc: usize) -> usize {
        self.set.defs[npc].character
    }
    pub fn health(&self, npc: usize) -> Option<Health> {
        self.npcs[npc].health
    }
    /// The NPC's kinematic body on `NPC_LAYER`; `None` once it is dead, or once `step` or `damage`
    /// has seen that someone else despawned it.
    pub fn body(&self, npc: usize) -> Option<Handle<Body>> {
        let n = &self.npcs[npc];
        (!n.lost && !n.health.is_some_and(|h| h.is_dead())).then(|| n.body.body())
    }
    /// Disables an NPC whose body is gone: its slot may already hold something else.
    fn notice_lost(&mut self, npc: usize, bodies: &Bodies) {
        if self.body(npc).is_some_and(|h| bodies.get(h).is_none()) {
            self.disable(npc);
            self.npcs[npc].lost = true;
        }
    }
    /// Whose body a query, a bullet or a blade hit.
    pub fn npc_of(&self, object: ObjectId) -> Option<usize> {
        (0..self.npcs.len()).find(|&i| self.body(i).is_some_and(|h| Bodies::object(h) == object))
    }

    /// Checks the data against the level: free start points and a way between consecutive stops.
    pub fn check(&mut self, scene: Scene) -> Result<(), Errors> {
        let mut errors = Vec::new();
        for i in 0..self.npcs.len() {
            let d = &self.set.defs[i];
            let n = &self.npcs[i];
            let lifted = Pose::at(self.set.points[usize::from(d.start)].1 + Vec3::Y * (0.5 * d.height + 0.02));
            let mut deepest = [Overlap::NONE];
            if scene.overlap(n.body.shape(), lifted, SOLID, &mut deepest) > 0 && deepest[0].depth > 0.02 {
                let at = format!("{}.ron start", d.name);
                let depth = format!("{:.2} m inside", deepest[0].depth);
                errors.push(EngineError::new(error::NPC_START, at, depth, "free space"));
            }
            let mut legs: Vec<(u8, u8)> = d.stops.windows(2).map(|w| (w[0].point, w[1].point)).collect();
            if let (Some(first), Some(last)) = (d.stops.first(), d.stops.last()) {
                legs.push((d.start, first.point));
                if d.mode == RouteMode::Loop {
                    legs.push((last.point, first.point));
                }
            }
            let mut out = Vec::with_capacity(MAX_POINTS + 1);
            for (a, b) in legs {
                // The same rule `plan` follows from a point: links only.
                if a != b && !nav::path(&self.set.points, &self.set.links, &[(a, 0.0)], b, |_, _| false, &mut out) {
                    let leg = format!("{} -> {}", self.set.points[usize::from(a)].0, self.set.points[usize::from(b)].0);
                    let at = format!("{}.ron route", d.name);
                    errors.push(EngineError::new(error::NPC_UNREACHABLE, at, leg, "a chain of links"));
                }
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(errors.into()) }
    }

    // ------------------------------------------------------------ commands

    fn set_state(&mut self, npc: usize, state: State) {
        // As `go_to` ignores an unknown point: a state no save could hold is not taken.
        let unknown = matches!(
            state,
            State::Talk(Target::Npc(n)) | State::Follow(Target::Npc(n)) | State::Flee(Target::Npc(n)) | State::Attack(Target::Npc(n))
                if n >= self.npcs.len()
        );
        if unknown || self.npcs[npc].mind.state == State::Disabled {
            return;
        }
        let m = &mut self.npcs[npc].mind;
        let interrupting = matches!(state, State::Talk(_) | State::React { .. });
        m.talked = match (m.state, state) {
            (State::Talk(with), State::React { .. }) => Some(with),
            (State::React { .. }, State::React { .. }) => m.talked,
            _ => None,
        };
        if interrupting {
            // A second interruption keeps the first return point.
            if !matches!(m.state, State::Talk(_) | State::React { .. }) {
                m.resume = m.state;
            }
        } else {
            (m.wait, m.face) = (0, None);
        }
        m.state = state;
        m.path.clear();
        m.next = 0;
        (m.best, m.stale, m.stuck) = (f32::MAX, 0, 0);
    }

    /// Ends an interruption: unlike a command, the rest of a waypoint wait and its heading stay.
    fn give_back(&mut self, npc: usize, state: State) {
        let m = &self.npcs[npc].mind;
        let (wait, face) = (m.wait, m.face);
        self.set_state(npc, state);
        let m = &mut self.npcs[npc].mind;
        (m.wait, m.face) = (wait, face);
    }

    pub fn idle(&mut self, npc: usize) {
        self.set_state(npc, State::Idle);
    }
    /// Continues the route at the stop it was heading for.
    pub fn follow_route(&mut self, npc: usize) {
        if !self.set.defs[npc].stops.is_empty() {
            self.set_state(npc, State::Route);
        }
    }
    /// `point` comes from `Npcs::point`; an unknown one is ignored.
    pub fn go_to(&mut self, npc: usize, point: u8) {
        if usize::from(point) < self.set.points.len() {
            self.set_state(npc, State::GoTo(point));
        }
    }
    pub fn talk(&mut self, npc: usize, with: Target) {
        let m = &self.npcs[npc].mind;
        // A talk under a reaction is still running: the next line must not cut the animation.
        if m.state != State::Talk(with) && m.talked != Some(with) {
            self.set_state(npc, State::Talk(with));
        }
    }
    /// Back to what it did before `talk`.
    pub fn end_talk(&mut self, npc: usize) {
        self.npcs[npc].mind.talked = None;
        if matches!(self.npcs[npc].mind.state, State::Talk(_)) {
            let back = self.npcs[npc].mind.resume;
            self.give_back(npc, back);
        }
    }
    /// Plays an action of the character, then returns.
    pub fn react(&mut self, npc: usize, action: &str) {
        if let Some(a) = self.set.defs[npc].actions.iter().position(|a| a.0 == action) {
            self.react_index(npc, a as u16);
        }
    }
    fn react_index(&mut self, npc: usize, action: u16) {
        let seconds = self.set.defs[npc].actions[usize::from(action)].1;
        let left = (seconds.clamp(0.0, MAX_REACT) * 60.0).round().max(1.0) as u32;
        self.set_state(npc, State::React { action, left });
    }
    pub fn follow(&mut self, npc: usize, target: Target) {
        self.set_state(npc, State::Follow(target));
    }
    pub fn flee(&mut self, npc: usize, from: Target) {
        self.set_state(npc, State::Flee(from));
    }
    /// Needs `attack` in the NPC file; otherwise it only follows.
    pub fn attack(&mut self, npc: usize, target: Target) {
        self.set_state(npc, State::Attack(target));
    }
    pub fn disable(&mut self, npc: usize) {
        self.set_state(npc, State::Disabled);
        self.npcs[npc].anim.attack = false;
    }

    /// Closes or opens a link, for barriers and doors. Walkers re-plan at once.
    pub fn block_link(&mut self, a: u8, b: u8, closed: bool) {
        if usize::from(a.max(b)) >= self.blocked.len() {
            return;
        }
        for (x, y) in [(a, b), (b, a)] {
            if let Some(row) = self.blocked.get_mut(usize::from(x)) {
                *row = if closed { *row | 1 << y } else { *row & !(1 << y) };
            }
        }
        for n in &mut self.npcs {
            n.mind.path.clear();
            n.mind.next = 0;
        }
    }

    /// A noise heard within `radius` metres of `at`. `noise` indexes `Names::noises`.
    pub fn noise(&mut self, noise: u16, at: Vec3, radius: f32) {
        for i in 0..self.npcs.len() {
            if self.npcs[i].mind.state != State::Disabled && self.npcs[i].body.position.distance(at) <= radius {
                self.events.push(NpcEvent::Heard { npc: i, noise });
                self.respond(i, Trigger::Noise(noise));
            }
        }
    }

    /// Applies damage whose target is an NPC body. NPCs without `health` cannot be hurt. A death
    /// takes the body out of `bodies`.
    pub fn damage(&mut self, d: &Damage, bodies: &mut Bodies) -> Outcome {
        if let Some(i) = self.npc_of(d.target) {
            self.notice_lost(i, bodies);
        }
        let Some(i) = self.npc_of(d.target) else { return Outcome::Ignored };
        let Some(health) = self.npcs[i].health.as_mut() else { return Outcome::Ignored };
        let outcome = health.apply(d, &mut self.deaths);
        self.deaths.drain().for_each(drop);
        match outcome {
            Outcome::Died => {
                self.disable(i);
                bodies.despawn(self.npcs[i].body.body());
                self.events.push(NpcEvent::Died { npc: i });
            }
            Outcome::Hurt => self.respond(i, Trigger::Hurt),
            Outcome::Ignored => {}
        }
        outcome
    }

    /// The first reaction for this trigger. The cause is always the player.
    fn respond(&mut self, npc: usize, on: Trigger) {
        let Some(&(_, what)) = self.set.defs[npc].reactions.iter().find(|r| r.0 == on) else { return };
        let target = Target::Player;
        match what {
            Response::React(a) => self.react_index(npc, a),
            Response::Flee => self.flee(npc, target),
            Response::Follow => self.follow(npc, target),
            Response::Attack => self.attack(npc, target),
        }
    }

    // ------------------------------------------------------------ story

    /// Connects story ids once, while loading. Every story point must be a point here.
    pub fn bind(&mut self, story: &Story) -> Result<(), Errors> {
        let mut errors = Vec::new();
        let names = |space| (0..u16::MAX).map(move |i| story.name(space, i)).take_while(|n| *n != "?");
        let mut bound = Binding::default();
        for name in names(Space::Point) {
            match self.point(name) {
                Some(p) => bound.points.push(p),
                None => {
                    let hint = closest(name, self.set.points.iter().map(|p| p.0.as_str()));
                    errors.push(EngineError::new(error::NPC_UNKNOWN_NAME, "story points", name, hint));
                }
            }
        }
        bound.actors = names(Space::Actor).map(|n| self.id(n)).collect();
        bound.anims = names(Space::Anim).map(str::to_owned).collect();
        bound.arrived = self.set.names().map(|n| story.id(Space::Event, &format!("{n}_arrived"))).collect();
        if errors.is_empty() {
            self.story = bound;
            Ok(())
        } else {
            Err(errors.into())
        }
    }

    /// Feed every story event. `Move` walks, `Anim` plays, subtitles start a talk, dialogue end stops it.
    pub fn handle(&mut self, event: &StoryEvent) {
        let actor = |b: &Binding, a: u16| b.actors.get(usize::from(a)).copied().flatten();
        match *event {
            StoryEvent::Move { actor: a, point, .. } => {
                if let (Some(i), Some(&p)) = (actor(&self.story, a), self.story.points.get(usize::from(point))) {
                    self.go_to(i, p);
                }
            }
            StoryEvent::Anim { actor: a, anim } => {
                if let Some(i) = actor(&self.story, a)
                    && let Some(name) = self.story.anims.get(usize::from(anim))
                    && let Some(x) = self.set.defs[i].actions.iter().position(|x| x.0 == *name)
                {
                    self.react_index(i, x as u16);
                }
            }
            StoryEvent::DialogueStart(_) => self.dialogue = (self.dialogue + 1).min(MAX_DIALOGUE),
            StoryEvent::DialogueEnd(_) => {
                self.dialogue = self.dialogue.saturating_sub(1);
                if self.dialogue == 0 {
                    (0..self.npcs.len()).for_each(|i| self.end_talk(i));
                }
            }
            StoryEvent::Subtitle { actor: Some(a), .. } => {
                // A bark outside a dialogue does not stop anyone.
                if let Some(i) = actor(&self.story, a)
                    && self.dialogue > 0
                {
                    self.talk(i, Target::Player);
                }
            }
            _ => {}
        }
    }

    /// Call after `step`: raises `<npc>_arrived` for those that reached their point.
    pub fn report(&self, story: &mut Story) {
        for (i, event) in self.story.arrived.iter().enumerate() {
            if self.arrived & (1 << i) != 0
                && let Some(e) = event
            {
                story.raise(*e);
            }
        }
    }

    // ------------------------------------------------------------ saves

    pub fn save(&self) -> NpcsSave {
        self.save_over(None)
    }

    /// `save` in the memory of an older one of the same data.
    fn save_over(&self, old: Option<NpcsSave>) -> NpcsSave {
        let (points, blocked, npcs) = old.map(|o| (o.points, o.blocked, o.npcs)).unwrap_or_default();
        let same = |mut to: String, name: &String| {
            to.clone_from(name);
            to
        };
        NpcsSave {
            step: self.step,
            points: remake(points, self.set.points.iter().map(|p| &p.0), same),
            blocked: refill(blocked, 0, self.blocked.iter().map(|&b| [b as u64, (b >> 64) as u64])),
            npcs: remake(npcs, self.npcs.iter().zip(&self.set.defs), |old, (n, d)| {
                let path = refill(old.mind.path, MAX_POINTS + 1, n.mind.path.iter().copied());
                SavedNpc {
                    name: same(old.name, &d.name),
                    position: n.body.position.to_array(),
                    mind: Mind { path, ..n.mind },
                    health: n.health.map(|h| h.current()),
                    velocity: n.body.velocity.to_array(),
                    airborne: n.body.ground().is_none(),
                    speed: n.speed,
                }
            }),
            dialogue: self.dialogue,
        }
    }

    /// Every field of a save, checked against the loaded data. A save is untrusted input.
    fn check_save(&self, save: &NpcsSave) -> Result<(), EngineError> {
        let points = self.set.points.len();
        let same = save.points.iter().eq(self.set.points.iter().map(|p| &p.0))
            && save.npcs.iter().map(|n| n.name.as_str()).eq(self.set.names())
            && save.blocked.len() == self.blocked.len();
        if !same {
            let measured = format!("{} npcs, {} points", save.npcs.len(), save.points.len());
            let limit = format!("{} npcs, {points} points, same names", self.npcs.len());
            return Err(EngineError::new(error::NPC_SAVE, "npc save", measured, limit));
        }
        let mut bad: Vec<String> = Vec::new();
        let mut need = |ok: bool, who: &str, field: &str| {
            if !ok {
                bad.push(format!("{who}.{field}"));
            }
        };
        need(save.step <= MAX_STEP, "save", "step");
        need(save.dialogue <= MAX_DIALOGUE, "save", "dialogue");
        let outside = if points < MAX_POINTS { u128::MAX << points } else { 0 };
        let blocked = save.blocked.iter().all(|b| (u128::from(b[0]) | u128::from(b[1]) << 64) & outside == 0);
        need(blocked, "save", "blocked");
        let point = |p: u8| usize::from(p) < points;
        let target = |t: Target| match t {
            Target::Player => true,
            Target::Npc(n) => n < self.npcs.len(),
        };
        let angle = |a: f32| (-7.0..=7.0).contains(&a);
        for (n, d) in save.npcs.iter().zip(&self.set.defs) {
            let (m, who) = (&n.mind, d.name.as_str());
            let state = |s: State| match s {
                State::Idle | State::Disabled => true,
                State::Route => !d.stops.is_empty(),
                State::GoTo(p) => point(p),
                State::React { action, left } => {
                    usize::from(action) < d.actions.len() && (1..=(MAX_REACT * 60.0) as u32).contains(&left)
                }
                State::Talk(t) | State::Follow(t) | State::Flee(t) | State::Attack(t) => target(t),
            };
            need(n.position.iter().all(|v| v.abs() <= MAX_COORDINATE), who, "position");
            need(Vec3::from(n.velocity).length() <= MAX_SPEED, who, "velocity");
            need((0.0..=MAX_SPEED).contains(&n.speed), who, "speed");
            let health = match (n.health, d.health) {
                (Some(h), Some(max)) => (0.0..=max).contains(&h) && (h > 0.0 || m.state == State::Disabled),
                (h, max) => h.is_none() && max.is_none(),
            };
            need(health, who, "health");
            need(state(m.state), who, "state");
            let interruption = matches!(m.resume, State::Talk(_) | State::React { .. } | State::Disabled);
            need(state(m.resume) && !interruption, who, "resume");
            let talked = m.talked.is_none_or(|t| target(t) && matches!(m.state, State::React { .. }));
            need(talked, who, "talked");
            need(angle(m.yaw), who, "yaw");
            need(m.face.is_none_or(angle), who, "face");
            need(usize::from(m.route) <= d.stops.len().saturating_sub(1), who, "route");
            need(m.wait <= (MAX_WAIT * 60.0) as u32, who, "wait");
            need(m.path.len() <= MAX_POINTS && m.path.iter().all(|p| point(*p)), who, "path");
            need(usize::from(m.next) <= m.path.len().saturating_sub(1), who, "next");
            need(m.avoid.iter().all(|&(a, b)| point(a) && point(b)), who, "avoid");
            need(usize::from(m.avoided) <= m.avoid.len(), who, "avoided");
            need(m.best >= 0.0 && m.best.is_finite(), who, "best");
            need(m.stale < STUCK_STEPS, who, "stale");
            need(m.ghost <= GHOST, who, "ghost");
            need(m.cooldown <= (MAX_REACT * 60.0) as u32, who, "cooldown");
            need(m.look_for < LOOK_CYCLE, who, "look_for");
        }
        if bad.is_empty() {
            return Ok(());
        }
        let limit = "values these npcs can have (docs/ai/npc.md)";
        Err(EngineError::new(error::NPC_SAVE, "npc save", bad.join(", "), limit))
    }

    pub fn save_with_bodies(&self) -> NpcsBodiesSave {
        self.save_with_bodies_over(None)
    }

    /// `save_with_bodies` in the memory of an older one of the same data.
    pub(crate) fn save_with_bodies_over(&self, old: Option<NpcsBodiesSave>) -> NpcsBodiesSave {
        let (state, actors) = old.map(|o| (o.state, o.actors)).unzip();
        let actor = |n: &Npc| (n.body.body(), n.body.save(), n.anim, n.lost);
        NpcsBodiesSave {
            state: self.save_over(state),
            actors: refill(actors.unwrap_or_default(), 0, self.npcs.iter().map(actor)),
            arrived: self.arrived,
        }
    }

    pub fn adopt(&mut self, s: &NpcsBodiesSave, bodies: &Bodies) -> Result<(), EngineError> {
        let bad = || EngineError::new(error::NPC_SAVE, "npc save", "actors", "matching restored bodies");
        self.check_save(&s.state)?;
        if s.actors.len() != self.npcs.len() || (s.arrived as u32) >> self.npcs.len() != 0 {
            return Err(bad());
        }
        let mut actors = Vec::with_capacity(self.npcs.len());
        for (i, &(h, ref state, anim, lost)) in s.actors.iter().enumerate() {
            let old = &s.state.npcs[i];
            if anim.action as usize >= self.set.defs[i].actions.len()
                || !anim.rate.is_finite()
                || !anim.yaw.is_finite()
                || anim.look.is_some_and(|v| !v.is_finite())
                || state.position != old.position
                || state.velocity != old.velocity
                || s.actors[..i].iter().any(|a| a.0 == h)
            {
                return Err(bad());
            }
            let mut c = self.npcs[i].body.clone();
            if lost || old.health == Some(0.) {
                if bodies.get(h).is_some() {
                    return Err(bad());
                }
                c.read_state(state)?;
                c.bind(h);
            } else {
                c.adopt(state, h, bodies)?;
            }
            actors.push(c);
        }
        self.step = s.state.step;
        self.arrived = s.arrived;
        self.dialogue = s.state.dialogue;
        for (to, from) in self.blocked.iter_mut().zip(&s.state.blocked) {
            *to = from[0] as u128 | (from[1] as u128) << 64;
        }
        for (i, (n, c)) in self.npcs.iter_mut().zip(actors).enumerate() {
            let old = &s.state.npcs[i];
            n.body = c;
            n.mind = old.mind.clone();
            n.mind.path.reserve(MAX_POINTS + 1 - n.mind.path.len());
            n.speed = old.speed;
            n.anim = s.actors[i].2;
            n.lost = s.actors[i].3;
            n.health = self.set.defs[i].health.map(|max| Health::from_current(max, old.health.unwrap_or(max)));
        }
        self.events.clear();
        self.deaths.clear();
        Ok(())
    }

    /// A save that does not match changes nothing. Every NPC gets a new body at its saved place, so
    /// handles from before are stale. Fails with E0502 if the game has filled `bodies` meanwhile.
    pub fn restore(&mut self, save: &NpcsSave, world: &StaticWorld, bodies: &mut Bodies) -> Result<(), EngineError> {
        self.check_save(save)?;
        self.step = save.step;
        for (to, from) in self.blocked.iter_mut().zip(&save.blocked) {
            *to = u128::from(from[0]) | u128::from(from[1]) << 64;
        }
        // All out first, so the pool has room for all of them.
        for n in &self.npcs {
            bodies.despawn(n.body.body());
        }
        for (i, (n, s)) in self.npcs.iter_mut().zip(&save.npcs).enumerate() {
            let mut path = std::mem::take(&mut n.mind.path);
            path.clear();
            path.extend_from_slice(&s.mind.path);
            n.mind = Mind { path, ..s.mind.clone() };
            // A new character, so nothing of the old one's motion is left. The step finds the ground;
            // one that was in the air must not get an extra step of falling.
            n.body = Character::new(n.config, s.position.into(), bodies)?;
            if !s.airborne {
                n.body.step(world, bodies, CharacterInput::default());
            }
            n.body.position = s.position.into();
            n.body.velocity = s.velocity.into();
            (n.speed, n.lost) = (s.speed, false);
            bodies.teleport(n.body.body(), Pose::at(n.body.position));
            n.anim = Anim { yaw: n.mind.yaw, rate: 1.0, ..Anim::default() };
            n.health = self.set.defs[i].health.map(|max| {
                let mut h = Health::new(max, 0.0);
                let lost = max - s.health.unwrap_or(max);
                let id = ObjectId::Moving(i as u32);
                let hit = Damage {
                    source: crate::combat::NOBODY,
                    target: id,
                    amount: lost,
                    point: Vec3::ZERO,
                    direction: Vec3::X,
                    impulse: 0.0,
                    kind: 0,
                };
                h.apply(&hit, &mut self.deaths);
                h
            });
            if n.health.is_some_and(|h| h.is_dead()) {
                bodies.despawn(n.body.body());
            }
        }
        self.deaths.drain().for_each(drop);
        self.arrived = 0;
        self.dialogue = save.dialogue;
        Ok(())
    }

    // ------------------------------------------------------------ step

    /// Advances one fixed 60 Hz step; call it after `Bodies::step`. Does not allocate.
    pub fn step(&mut self, world: &StaticWorld, bodies: &mut Bodies, input: &NpcInput) {
        self.step += 1;
        self.arrived = 0;
        for i in 0..self.npcs.len() {
            self.npcs[i].anim.attack = false;
            self.notice_lost(i, bodies);
            let state = self.npcs[i].mind.state;
            if state == State::Disabled {
                continue;
            }
            if (self.step + i as u64).is_multiple_of(SIGHT_EVERY) {
                self.sight(i, Scene { world, moving: bodies.colliders() }, input);
            }
            let from_view = self.npcs[i].body.position - input.view;
            let far = from_view.length() > FAR || (from_view.length() > UNSEEN && from_view.dot(input.view_dir) < 0.0);
            let ticks = if far && !matches!(state, State::Talk(_)) { 6 } else { 1 };
            if ticks == 6 && !(self.step + i as u64).is_multiple_of(6) {
                continue;
            }
            let want = self.think(i, Scene { world, moving: bodies.colliders() }, input, ticks);
            self.act(i, world, bodies, input, want, ticks);
        }
    }

    fn sight(&mut self, i: usize, scene: Scene, input: &NpcInput) {
        let d = &self.set.defs[i];
        let Some(cone) = d.sight else { return };
        let n = &self.npcs[i];
        let eye = n.body.position + Vec3::Y * (d.height * 0.9);
        let to = input.player + Vec3::Y * EYE - eye;
        let seen = to.length() <= cone.distance
            && forward(n.mind.yaw).angle_between(flat(to)) <= cone.angle
            && scene
                .raycast(eye, to, to.length(), SOLID)
                .is_none_or(|h| flat(h.point - input.player).length() < PLAYER_REACH);
        let was = std::mem::replace(&mut self.npcs[i].mind.seen, seen);
        if seen && !was {
            self.events.push(NpcEvent::Saw { npc: i });
            // Seeing the player again does not interrupt fleeing, a talk or a story walk.
            if matches!(self.npcs[i].mind.state, State::Idle | State::Route) {
                self.respond(i, Trigger::Seen);
            }
        }
    }

    fn target(&self, t: Target, input: &NpcInput) -> Vec3 {
        match t {
            Target::Player => input.player,
            Target::Npc(n) => self.npcs.get(n).map_or(input.player, |n| n.body.position),
        }
    }

    /// Plans a way to `goal`. False when there is none.
    fn plan(&mut self, i: usize, scene: Scene, goal: u8) -> bool {
        let n = &mut self.npcs[i];
        let points = &self.set.points;
        let here = n.body.position;
        let mut sources = [(0u8, 0.0f32); 5];
        let mut count = 0;
        let near = |p: Vec3| flat(p - here).length() < 0.4 && (p.y - here.y).abs() < 1.0;
        if let Some(at) = points.iter().position(|p| near(p.1)) {
            sources[0] = (at as u8, 0.0);
            count = 1;
        } else {
            // The nearest points it can walk to in a straight line.
            let mut tried = 0u128;
            while count < 4 {
                let next = (0..points.len())
                    .filter(|p| tried & (1 << p) == 0)
                    .min_by(|a, b| points[*a].1.distance_squared(here).total_cmp(&points[*b].1.distance_squared(here)));
                let Some(p) = next else { break };
                tried |= 1 << p;
                if clear(scene, &n.probe, here, points[p].1) {
                    sources[count] = (p as u8, points[p].1.distance(here));
                    count += 1;
                }
            }
            let end = points[usize::from(goal)].1;
            if clear(scene, &n.probe, here, end) {
                sources[count] = (goal, end.distance(here));
                count += 1;
            }
        }
        let (avoid, closed) = (n.mind.avoid, &self.blocked);
        let avoided = usize::from(n.mind.avoided.min(4));
        let blocked = |a: u8, b: u8| {
            closed[usize::from(a)] & (1 << b) != 0 || avoid[..avoided].iter().any(|&l| l == (a, b) || l == (b, a))
        };
        let found = nav::path(points, &self.set.links, &sources[..count], goal, blocked, &mut n.mind.path);
        n.mind.next = 0;
        (n.mind.best, n.mind.stale) = (f32::MAX, 0);
        found
    }

    /// Walks towards `goal`; returns true once there.
    fn travel(&mut self, i: usize, scene: Scene, goal: u8, want: &mut Want) -> bool {
        if self.npcs[i].mind.path.last() != Some(&goal) && !self.plan(i, scene, goal) {
            let m = &mut self.npcs[i].mind;
            (m.wait, m.avoided, m.stuck) = (RETRY_WAIT, 0, 0);
            self.events.push(NpcEvent::Unreachable { npc: i, point: goal });
            return false;
        }
        loop {
            let n = &mut self.npcs[i];
            let last = usize::from(n.mind.next) + 1 == n.mind.path.len();
            let at = self.set.points[usize::from(n.mind.path[usize::from(n.mind.next)])].1;
            let d = at - n.body.position;
            if flat(d).length() > if last { 0.03 } else { 0.25 } || d.y.abs() > 1.0 {
                want.to = Some((at, last));
                return false;
            }
            if last {
                n.mind.path.clear();
                n.mind.next = 0;
                (n.mind.stuck, n.mind.avoided) = (0, 0);
                return true;
            }
            n.mind.next += 1;
            (n.mind.best, n.mind.stale) = (f32::MAX, 0);
        }
    }

    fn arrive(&mut self, i: usize, point: u8) {
        self.arrived |= 1 << i;
        self.events.push(NpcEvent::Arrived { npc: i, point });
    }

    /// Follow a moving target: straight when in sight, else over the graph.
    fn chase(&mut self, i: usize, scene: Scene, at: Vec3, keep: f32, want: &mut Want) {
        let here = self.npcs[i].body.position;
        let distance = flat(at - here).length();
        if distance <= keep && (at.y - here.y).abs() < 1.5 {
            want.face = Some(heading(at - here));
            return;
        }
        want.run = distance > keep + 3.0;
        // Short of the target, whose own body would otherwise block the view of it.
        let short = here.lerp(at, (1.0 - (self.set.defs[i].radius + PLAYER_REACH) / distance).max(0.0));
        if clear(scene, &self.npcs[i].probe, here, short) {
            self.npcs[i].mind.path.clear();
            want.to = Some((at, false));
            return;
        }
        let near = (0..self.set.points.len())
            .min_by(|a, b| {
                self.set.points[*a].1.distance_squared(at).total_cmp(&self.set.points[*b].1.distance_squared(at))
            })
            .map(|p| p as u8);
        if let Some(goal) = near {
            self.travel(i, scene, goal, want);
        }
    }

    fn think(&mut self, i: usize, scene: Scene, input: &NpcInput, ticks: u32) -> Want {
        let mut want = Want::default();
        let m = &mut self.npcs[i].mind;
        m.cooldown = m.cooldown.saturating_sub(ticks);
        m.ghost = m.ghost.saturating_sub(ticks);
        if !matches!(m.state, State::React { .. }) {
            want.face = m.face;
        }
        if m.wait > 0 && matches!(m.state, State::Route | State::GoTo(_) | State::Flee(_)) {
            m.wait = m.wait.saturating_sub(ticks);
            return want;
        }
        match m.state {
            State::Idle | State::Disabled => {}
            State::Route => {
                let d = &self.set.defs[i];
                let stop = d.stops[usize::from(m.route).min(d.stops.len() - 1)];
                if self.travel(i, scene, stop.point, &mut want) {
                    self.arrive(i, stop.point);
                    let d = &self.set.defs[i];
                    let m = &mut self.npcs[i].mind;
                    (m.wait, m.face) = (stop.wait, stop.face);
                    let last = d.stops.len() - 1;
                    match d.mode {
                        RouteMode::Loop => m.route = if usize::from(m.route) >= last { 0 } else { m.route + 1 },
                        RouteMode::PingPong => {
                            if last > 0 {
                                if usize::from(m.route) == if m.backwards { 0 } else { last } {
                                    m.backwards = !m.backwards;
                                }
                                m.route = if m.backwards { m.route - 1 } else { m.route + 1 };
                            }
                        }
                        RouteMode::Once => {
                            if usize::from(m.route) >= last {
                                m.state = State::Idle;
                                self.events.push(NpcEvent::RouteDone { npc: i });
                            } else {
                                m.route += 1;
                            }
                        }
                    }
                }
            }
            State::GoTo(point) => {
                if self.travel(i, scene, point, &mut want) {
                    self.arrive(i, point);
                    self.npcs[i].mind.state = State::Idle;
                }
            }
            State::Talk(with) => {
                let to = self.target(with, input) - self.npcs[i].body.position;
                want.face = Some(heading(to));
            }
            State::React { action, left } => {
                if left > ticks {
                    m.state = State::React { action, left: left - ticks };
                } else {
                    let back = m.talked.map_or(m.resume, State::Talk);
                    self.give_back(i, back);
                }
            }
            State::Follow(t) => {
                let keep = self.set.defs[i].follow_distance;
                self.chase(i, scene, self.target(t, input), keep, &mut want);
            }
            State::Flee(t) => {
                let threat = self.target(t, input);
                let here = self.npcs[i].body.position;
                if here.distance(threat) >= FLEE_SAFE {
                    let route = if self.set.defs[i].stops.is_empty() { State::Idle } else { State::Route };
                    self.set_state(i, route);
                    return want;
                }
                want.run = true;
                // Keep the goal until it is reached, else pick the point that gains the most. With no point
                // further from the threat than here, it stands its ground.
                let goal = self.npcs[i].mind.path.last().copied().or_else(|| {
                    let score = |p: Vec3| p.distance(threat) - 0.5 * p.distance(here);
                    (0..self.set.points.len())
                        .filter(|p| self.set.points[*p].1.distance(threat) > here.distance(threat) + 1.0)
                        .max_by(|a, b| score(self.set.points[*a].1).total_cmp(&score(self.set.points[*b].1)))
                        .map(|p| p as u8)
                });
                if let Some(goal) = goal {
                    self.travel(i, scene, goal, &mut want);
                }
            }
            State::Attack(t) => {
                let at = self.target(t, input);
                let Some(a) = self.set.defs[i].attack else {
                    let keep = self.set.defs[i].follow_distance;
                    self.chase(i, scene, at, keep, &mut want);
                    return want;
                };
                self.chase(i, scene, at, a.range, &mut want);
                if want.to.is_none() {
                    want.run = false;
                    let facing = want.face.is_some_and(|f| wrap_angle(f - self.npcs[i].mind.yaw).abs() < 0.3);
                    let m = &mut self.npcs[i].mind;
                    if facing && m.cooldown == 0 {
                        m.cooldown = (a.every * 60.0).round() as u32;
                        want.attack = true;
                    }
                }
            }
        }
        want
    }

    /// Steers around the player and other NPCs. Returns the velocity and whether one of them is in the way.
    fn avoid(&self, i: usize, mut v: Vec3, input: &NpcInput) -> (Vec3, bool) {
        let (here, radius) = (self.npcs[i].body.position, self.set.defs[i].radius);
        let speed = v.length();
        let mut crowded = false;
        let ghost = self.npcs[i].mind.ghost > 0;
        let others = self
            .npcs
            .iter()
            .enumerate()
            .filter(|(j, n)| *j != i && !ghost && n.mind.state != State::Disabled && n.mind.ghost == 0);
        let others = others.map(|(j, n)| (n.body.position, self.set.defs[j].radius));
        for (at, r) in others.chain([(input.player, 0.35)]) {
            let d = flat(at - here);
            let gap = d.length() - radius - r;
            if gap > 1.0 || (at.y - here.y).abs() > 1.5 || speed == 0.0 {
                continue;
            }
            let towards = d.normalize_or_zero();
            if v.dot(towards) <= 0.0 {
                continue;
            }
            crowded = true;
            // Pass on the side away from it. Nearly head-on, both keep to their own right.
            let right = Vec3::new(-v.z, 0.0, v.x).normalize_or_zero();
            let side = if right.dot(towards) > 0.2 { -right } else { right };
            v += (side * 1.5 - towards * 0.5) * speed * (1.0 - gap.max(0.0));
            v = v.clamp_length_max(speed);
            if gap < 0.08 {
                v -= towards * v.dot(towards).max(0.0);
            }
        }
        (v, crowded)
    }

    fn act(&mut self, i: usize, world: &StaticWorld, bodies: &mut Bodies, input: &NpcInput, want: Want, ticks: u32) {
        let dt = ticks as f32 / 60.0;
        let d = &self.set.defs[i];
        let (walk, run, radius) = (d.walk_speed, d.run_speed, d.radius);
        let here = self.npcs[i].body.position;
        let mut velocity = Vec3::ZERO;
        let mut face = want.face;
        let mut turning = false;
        let mut crowded = false;
        if let Some((at, exact)) = want.to {
            let to = flat(at - here);
            let distance = to.length();
            let gait = if want.run { run } else { walk };
            let speed = if exact { gait.min(distance / dt) } else { gait };
            velocity = to.normalize_or_zero() * speed;
            face = (distance > 0.1).then(|| heading(to));
            if self.npcs[i].speed < 0.1
                && face.is_some_and(|f| wrap_angle(f - self.npcs[i].mind.yaw).abs() > TURN_IN_PLACE)
            {
                velocity = Vec3::ZERO;
                turning = true;
            } else {
                (velocity, crowded) = self.avoid(i, velocity, input);
                self.watch_progress(i, distance, crowded, input, ticks);
            }
        }

        let n = &mut self.npcs[i];
        if let Some(f) = face {
            let off = wrap_angle(f - n.mind.yaw);
            n.mind.yaw = wrap_angle(n.mind.yaw + off.clamp(-TURN_RATE * dt, TURN_RATE * dt));
            turning |= off.abs() > 0.3;
        }

        // 10 Hz: one sweep and one ray instead of six character steps.
        let scene = Scene { world, moving: bodies.colliders() };
        let moved = ticks > 1 && velocity != Vec3::ZERO && slide_far(n, scene, velocity * dt, radius);
        if moved {
            bodies.teleport(n.body.body(), Pose::at(n.body.position));
        }
        // Standing still on the ground at 10 Hz needs no physics at all.
        // On a body it may be carried, so only the static world lets it rest.
        let resting =
            ticks > 1 && velocity == Vec3::ZERO && n.body.ground().is_some_and(|g| bodies.handle(g.object).is_none());
        if !moved && !resting {
            let walk_input = Vec2::new(velocity.x, velocity.z) / run;
            for _ in 0..ticks {
                n.body.step(world, bodies, CharacterInput { walk: walk_input, ..Default::default() });
            }
        }
        n.speed = flat(n.body.position - here).length() / dt;

        let look = self.look(i, input, ticks);
        let d = &self.set.defs[i];
        let n = &mut self.npcs[i];
        let (action, rate) = match n.mind.state {
            State::React { action, .. } => (action, 1.0),
            _ if n.speed > (walk + run) * 0.5 => (RUN, n.speed / d.run_clip_speed),
            _ if n.speed > 0.1 => (WALK, n.speed / d.walk_clip_speed),
            State::Talk(_) => (TALK, 1.0),
            _ if turning && !crowded => (TURN, 1.0),
            _ => (IDLE, 1.0),
        };
        n.anim = Anim { action, rate, yaw: n.mind.yaw, look, attack: want.attack };
    }

    /// Stuck detection: re-plan, then give up the link, then give up the goal.
    fn watch_progress(&mut self, i: usize, distance: f32, crowded: bool, input: &NpcInput, ticks: u32) {
        let here = self.npcs[i].body.position;
        let player_close = flat(input.player - here).length() < self.set.defs[i].radius + 0.9;
        let m = &mut self.npcs[i].mind;
        if distance < m.best - PROGRESS {
            (m.best, m.stale) = (distance, 0);
            return;
        }
        m.stale += ticks;
        if m.stale < STUCK_STEPS {
            return;
        }
        (m.best, m.stale) = (f32::MAX, 0);
        self.events.push(NpcEvent::Stuck { npc: i });
        if self.log {
            let (code, name) = (error::NPC_STUCK.code, error::NPC_STUCK.name);
            let who = &self.set.defs[i].name;
            eprintln!("{code} {name}  {who} at ({:.2}, {:.2}, {:.2}) step {}", here.x, here.y, here.z, self.step);
        }
        // Someone in the way is no reason to distrust the link. NPCs pass through each other for a
        // while; the player is waited for.
        if crowded {
            if !player_close {
                m.ghost = GHOST;
            }
            return;
        }
        m.stuck = m.stuck.saturating_add(1);
        let next = usize::from(m.next);
        if m.stuck >= 2 && next > 0 && next < m.path.len() {
            m.avoid[usize::from(m.avoided % 4)] = (m.path[next - 1], m.path[next]);
            m.avoided = (m.avoided + 1).min(4);
        } else if m.stuck >= 4 {
            // Nothing left to try from here.
            (m.wait, m.avoided, m.stuck) = (RETRY_WAIT, 0, 0);
            if let Some(&point) = m.path.last() {
                self.events.push(NpcEvent::Unreachable { npc: i, point });
            }
        }
        self.npcs[i].mind.path.clear();
        self.npcs[i].mind.next = 0;
    }

    fn look(&mut self, i: usize, input: &NpcInput, ticks: u32) -> Option<Vec3> {
        let d = &self.set.defs[i];
        let cone = d.look?;
        let partner = match self.npcs[i].mind.state {
            State::Talk(t) => Some(self.target(t, input) + Vec3::Y * EYE),
            _ => None,
        };
        let n = &mut self.npcs[i];
        let head = n.body.position + Vec3::Y * (d.height * 0.9);
        if matches!(n.mind.state, State::Flee(_)) {
            return None;
        }
        let talking = partner.is_some();
        let target = partner.unwrap_or(input.player + Vec3::Y * EYE);
        let to = target - head;
        let inside = to.length() <= cone.distance && forward(n.mind.yaw).angle_between(flat(to)) <= cone.angle;
        // Look for 3 s, away for 2 s, out of step with the others.
        n.mind.look_for = if inside { (n.mind.look_for + ticks) % LOOK_CYCLE } else { 0 };
        let glancing = (n.mind.look_for + i as u32 * 17) % LOOK_CYCLE < LOOK_FOR;
        (talking || (inside && glancing)).then(|| glam::Quat::from_rotation_y(-n.mind.yaw) * to.normalize_or_zero())
    }
}

/// Whether a ball of the NPC's size gets from `a` to `b` at waist height.
fn clear(scene: Scene, probe: &Shape, a: Vec3, b: Vec3) -> bool {
    let lift = Vec3::Y * 0.9;
    let d = b - a;
    scene.sweep(probe, Pose::at(a + lift), d, d.length(), SOLID).is_none()
}

/// The cheap move of far NPCs. False when anything is near enough to need the real character step.
fn slide_far(n: &mut Npc, scene: Scene, delta: Vec3, radius: f32) -> bool {
    let step = CharacterConfig::default().step_height;
    // The capsule sits above kerbs, so only walls and tall things stop it.
    let lift = step + (n.body.height() - step).max(2.0 * radius) * 0.5 + 0.01;
    let from = Pose::at(n.body.position + Vec3::Y * lift);
    if scene.sweep(&n.raised, from, delta, delta.length(), SOLID).is_some() {
        return false;
    }
    let above = n.body.position + delta + Vec3::Y * (step + 0.1);
    let Some(ground) = scene.raycast(above, Vec3::NEG_Y, 2.0 * step + 0.2, SOLID) else { return false };
    if ground.normal.y < 0.7 || ground.started_inside {
        return false;
    }
    n.body.position = Vec3::new(above.x, ground.point.y, above.z);
    true
}
