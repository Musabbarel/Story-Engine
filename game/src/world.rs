//! The state of one run of the level, built from the package. Reset builds a new one.

use std::sync::Arc;

use glam::{Mat4, Quat, Vec3};
use story_engine::anim::{AnimEvent, Palette, Player};
use story_engine::combat::{Ballistics, Damage, Death, Explosives, Melee, Weapon};
use story_engine::core::error::EngineError;
use story_engine::core::event::EventQueue;
use story_engine::core::input::StepInput;
use story_engine::core::pool::{Handle, WhenFull};
use story_engine::fps::level::{self, fail, node_bounds, node_hull, node_pose, prop, spawn};
use story_engine::fps::{Booms, Cues, Walker, hands, hud, people};
use story_engine::fracture::Fractures;
use story_engine::npc::{CharacterNames, Names, NpcSet, Npcs};
use story_engine::particles::Particles;
use story_engine::physics::{
    Bodies, BodiesConfig, BodyDesc, Impact, Joint, Layers, Pose, Shape, StaticWorld, SurfaceId,
};
use story_engine::story::{Space, Story, StoryEvent};
use story_engine::ui::Choice;

use crate::content::{Content, ITEMS};

pub use story_engine::fps::level::Prop;
pub use story_engine::fps::{Boom, Person as NpcActor, Toss};

pub const WALK_SPEED: f32 = 3.3;
pub const RUN_SPEED: f32 = 5.5;
pub const EYE: f32 = 1.65;
pub const DOOR_ANGLE: f32 = 100.0;
/// Moves the hands from where the model has them, in view space: closer to the eye the forearms fill
/// the picture.
pub const HANDS_AT: Vec3 = Vec3::new(0.0, -0.08, -0.16);
/// Steps a target takes to fall back and stand up again.
pub const TARGET_STEPS: u32 = 90;
/// Layer of the unseen `barrier` solids around the yard. Shots and blades pass them.
const BARRIER: Layers = Layers(1 << 1);
const STRIKABLE: Layers = Layers(!BARRIER.0);
/// `crates[..CRATES]` are crates; the barrels after them are carried the same way but explode.
pub const CRATES: usize = 10;
pub const BARRELS: usize = 4;
/// What a thrown grenade is made of, for its bounce.
pub const GRENADE_SURFACE: SurfaceId = SurfaceId(1);
/// Live charges: the barrels, a stack of grenades and some to spare.
const CHARGES: usize = 16;
/// Blasts still lighting the scene and shaking the camera.
pub const BOOMS: usize = 16;

pub struct Target {
    pub prop: Prop,
    pub base: Pose,
    /// Pivot: the bottom of the mesh.
    pub pivot: Vec3,
    pub left: u32,
    pub hits: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    Door,
    Item(usize),
    Crate(usize),
    Guard,
}

pub struct World {
    pub content: Arc<Content>,
    pub input: StepInput,
    pub steps: u64,
    pub statics: StaticWorld,
    pub bodies: Bodies,
    pub impacts: EventQueue<Impact>,
    /// The player and their look.
    pub walker: Walker,
    pub crates: Vec<Prop>,
    pub ball: Prop,
    pub door: Prop,
    pub hinge: Handle<Joint>,
    pub door_open: bool,
    pub targets: Vec<Target>,
    pub items: Vec<Prop>,
    /// What `items` collide with, for the sweep of a drop.
    pub item_shapes: Vec<Shape>,
    pub owned: [bool; 4],
    pub explosives: Explosives,
    /// Grenades left in the stack, carried or on the ground.
    pub grenades: u8,
    pub toss: Toss,
    pub booms: Booms,
    pub current: Option<usize>,
    pub wanted: Option<usize>,
    pub weapons: Vec<Weapon>,
    pub carried: Option<usize>,
    pub ballistics: Ballistics,
    pub melee: Melee,
    pub damage: EventQueue<Damage>,
    pub deaths: EventQueue<Death>,
    pub fractures: Fractures,
    /// Level node of each breakable, in registration order.
    pub breakables: Vec<u32>,
    pub npcs: Npcs,
    pub actors: Vec<NpcActor>,
    pub guard: usize,
    pub hands: Player,
    pub palette: Palette,
    pub anim_events: EventQueue<AnimEvent>,
    /// Footstep markers of people's clips.
    pub people_events: EventQueue<AnimEvent>,
    pub story: Story,
    pub story_events: Vec<StoryEvent>,
    /// Story interactable ids by name order of `INTERACTABLES`.
    pub interactables: [u16; 9],
    pub prompt: Option<(u16, Option<u16>)>,
    pub choices: usize,
    /// The choice the wheel stands on; `use` takes it.
    pub choice_focus: usize,
    pub particles: Particles<'static>,
    /// Muzzle flash, simulated in the space of the hand socket so it stays on the gun while hands and player move.
    pub flash: Particles<'static>,
    /// (sound, position) of this and earlier steps not yet played.
    pub sounds: Cues,
    pub checkpoint: bool,
    pub checkpoints: u32,
    pub notice: (&'static str, u32),
}

pub const INTERACTABLES: [&str; 9] =
    ["door", "pistol", "sword", "cup", "crate", "carried", "guard", "grenade", "barrel"];

impl World {
    pub fn new(content: Arc<Content>) -> Result<World, Vec<EngineError>> {
        let one = |e: EngineError| vec![e];
        let level = &content.level;
        let mut bodies = Bodies::new(BodiesConfig { bodies: 256, contacts: 2048, ..BodiesConfig::default() });
        let statics = level::statics(level, BARRIER).map_err(one)?;

        let at = |name: &str| spawn(level, name).map(|v| Vec3::from(v.min));
        let feet = at("player").map_err(one)?;
        let walker = Walker::new(feet, WALK_SPEED, RUN_SPEED, &mut bodies).map_err(one)?;

        bodies.set_material(GRENADE_SURFACE, story_engine::physics::Material { friction: 0.7, bounce: 0.45 });
        let mut crates = Vec::new();
        for i in 1..=CRATES {
            crates.push(prop(level, &mut bodies, &format!("crate_{i:02}"), 100.0).map_err(one)?);
        }
        let mut explosives = Explosives::new(content.explosives.clone(), CHARGES);
        // Blasts go through the barrier, as shots do.
        explosives.layers = STRIKABLE;
        let barrel = content.explosives.id("barrel").expect("checked by Content::load");
        for i in 1..=BARRELS {
            // About 45 kg in the box around the mesh.
            let prop = prop(level, &mut bodies, &format!("barrel_{i:02}"), 150.0).map_err(one)?;
            if let Some(body) = prop.body {
                explosives.place(barrel, &bodies, body).expect("room for every barrel");
            }
            crates.push(prop);
        }
        let ball = prop(level, &mut bodies, "ball_01", 120.0).map_err(one)?;
        let node = spawn(level, "ball_01").map_err(one)?.node;
        let (min, max) = node_bounds(level, node).map_err(one)?;
        // A ball rolls, a box does not.
        let mut ball = ball;
        if let Some(h) = ball.body.take() {
            bodies.despawn(h);
        }
        let shape = Shape::sphere((max - min).max_element() * 0.5).map_err(one)?;
        ball.desc = BodyDesc::dynamic(shape, 120.0, node_pose(level, node).1).map_err(one)?;
        ball.body = bodies.spawn(&ball.desc);

        let (door, hinge) = level::door(level, &mut bodies, "door_01", DOOR_ANGLE).map_err(one)?;

        let mut targets = Vec::new();
        for i in 1..=3 {
            let name = format!("target_{i:02}");
            let node = spawn(level, &name).map_err(one)?.node;
            let (min, _) = node_bounds(level, node).map_err(one)?;
            let base = node_pose(level, node).1;
            let desc = BodyDesc::kinematic(node_hull(level, node).map_err(one)?, base);
            let body = bodies.spawn(&desc);
            let pivot = base.position() + base.rotation() * Vec3::new(0.0, min.y, 0.0);
            targets.push(Target { prop: Prop { node, body, desc }, base, pivot, left: 0, hits: 0 });
        }
        let items = ITEMS
            .iter()
            .map(|n| prop(level, &mut bodies, &format!("item_{n}"), 400.0).map_err(one))
            .collect::<Result<Vec<_>, _>>()?;
        let item_shapes = items.iter().map(|p| node_hull(level, p.node).map_err(one)).collect::<Result<Vec<_>, _>>()?;

        let (fractures, breakables) = level::breakables(level, &mut bodies, 64)?;

        let person = &content.person;
        let actions: Vec<(&str, f32)> = person.character.actions().iter().map(|a| (a.name(), a.seconds())).collect();
        let names = Names { characters: &[CharacterNames { name: "person", actions: &actions }], noises: &["shot"] };
        let spawns: Vec<(&str, Vec3)> =
            level.volumes.iter().filter(|v| v.kind == 1).map(|v| (level.name(v.name), v.min.into())).collect();
        let set = NpcSet::load_dir_with(content.data.join("npcs"), &names, &spawns)?;
        let mut npcs = Npcs::new(set, &mut bodies).map_err(one)?;
        npcs.log = false;
        let guard = npcs.id("npc_guard").ok_or_else(|| vec![fail("npcs", "no npc_guard", "npc_guard.ron")])?;
        let actors = people::people(&npcs, person).map_err(one)?;

        let story = Story::load_dir(content.data.join("story")).map_err(|e| e.0)?;
        npcs.bind(&story)?;
        let mut interactables = [0; INTERACTABLES.len()];
        for (slot, name) in interactables.iter_mut().zip(INTERACTABLES) {
            *slot = story
                .id(Space::Interactable, name)
                .ok_or_else(|| vec![fail("story.ron", format!("no interactable `{name}`"), "one per thing")])?;
        }

        let item = |n: &str| content.items.get(n).expect("checked by Content::load");
        let weapons = ITEMS.iter().enumerate().map(|(i, n)| Weapon::new(item(n), 17 + i as u64)).collect();
        let story_engine::combat::ActionDef::Melee(blade) = item("sword").action else {
            return Err(vec![fail("items/sword.ron", "not Melee", "use: Melee(..)")]);
        };
        let mut melee = Melee::new(blade).map_err(one)?;
        melee.layers = STRIKABLE;
        let mut ballistics = Ballistics::new(5);
        ballistics.layers = STRIKABLE;
        let hands_idle =
            content.hands.character.action("idle").ok_or_else(|| vec![fail("hands.ron", "no idle", "idle")])?;

        Ok(World {
            input: StepInput::default(),
            steps: 0,
            statics,
            impacts: EventQueue::new(128, WhenFull::RecycleOldest),
            walker,
            crates,
            ball,
            door,
            hinge,
            door_open: false,
            targets,
            items,
            item_shapes,
            owned: [false; 4],
            explosives,
            grenades: content.stack,
            toss: Toss::Ready,
            booms: Booms::new(BOOMS),
            current: None,
            wanted: None,
            weapons,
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
            guard,
            hands: Player::new(100, hands_idle),
            palette: Palette::default(),
            anim_events: EventQueue::new(64, WhenFull::RecycleOldest),
            people_events: EventQueue::new(8, WhenFull::Skip),
            story,
            story_events: Vec::with_capacity(256),
            interactables,
            prompt: None,
            choices: 0,
            choice_focus: 0,
            particles: Particles::default(),
            flash: Particles::default(),
            sounds: Cues::default(),
            checkpoint: false,
            checkpoints: 0,
            notice: ("", 0),
            bodies,
            content,
        })
    }

    pub fn eye(&self) -> Vec3 {
        self.walker.eye()
    }

    pub fn view(&self) -> Quat {
        self.walker.view()
    }

    /// The hands' model matrix for an eye there. What is drawn and what a blade sweeps.
    pub fn hands_matrix(&self, eye: Vec3) -> Mat4 {
        hands::matrix(eye, self.view(), HANDS_AT, self.content.hands.armature)
    }

    /// Choices of the running dialogue, for the UI.
    pub fn choice(&self, i: usize) -> Option<Choice<'_>> {
        hud::choice(&self.story, i)
    }

    pub fn sound(&mut self, sound: usize, at: Vec3) {
        self.sounds.push(sound, at);
    }
}
