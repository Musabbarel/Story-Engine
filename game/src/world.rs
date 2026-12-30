//! The state of one run of the level, built from the package. Reset builds a new one.

use std::sync::Arc;

use angine_engine::anim::{AnimEvent, Palette, Player};
use angine_engine::combat::{Ballistics, Charge, Damage, Death, Explosives, Flash, Melee, Shake, Weapon};
use angine_engine::core::error::AngineError;
use angine_engine::core::event::EventQueue;
use angine_engine::core::input::StepInput;
use angine_engine::core::pool::{Handle, WhenFull};
use angine_engine::fracture::{Definition, Fractures, Material, Record};
use angine_engine::npc::{CharacterNames, Names, NpcSet, Npcs};
use angine_engine::particles::Particles;
use angine_engine::physics::{
    Bodies, BodiesConfig, Body, BodyDesc, Character, CharacterConfig, Collider, Impact, Joint, JointDesc, Layers, Pose,
    Radians, Shape, StaticWorld, SurfaceId, Triangle,
};
use angine_engine::story::{Space, Story, StoryEvent};
use angine_engine::ui::Choice;
use angine_pack::Package;
use angine_pack::package::{NONE, VolumeRec};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::content::{Content, ITEMS, fail};

pub const WALK_SPEED: f32 = 3.3;
pub const RUN_SPEED: f32 = 5.5;
pub const EYE: f32 = 1.65;
pub const DOOR_ANGLE: f32 = 100.0;
/// Moves the hands from where the model has them, in view space: closer to the eye the forearms fill
/// the picture.
pub const HANDS_AT: Vec3 = Vec3::new(0.0, -0.08, -0.16);
/// Set in the `fracture` mesh id of a whole object, to tell it from a piece's.
pub const INTACT: u32 = 1 << 31;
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

/// A level node the simulation moves. `shape_offset` is the centre of its mesh in node space.
pub struct Prop {
    pub node: u32,
    pub body: Option<Handle<Body>>,
    pub desc: BodyDesc,
}

pub struct Target {
    pub prop: Prop,
    pub base: Pose,
    /// Pivot: the bottom of the mesh.
    pub pivot: Vec3,
    pub left: u32,
    pub hits: u32,
}

pub struct NpcActor {
    pub player: Player,
    pub action: u16,
    pub previous: (Vec3, f32),
    pub dead: bool,
}

/// Where a throw stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Toss {
    #[default]
    Ready,
    /// Arm drawn back while `fire` is held. The charge is in the hand, not lit.
    Drawn(Handle<Charge>),
    /// Let go; it leaves the hand at the `release` marker.
    Swinging(Handle<Charge>),
    /// Steps left of the throw.
    Recover(u8),
}

/// A blast, for the light and the camera. Drawing only, so a save does not keep it.
#[derive(Clone, Copy, Debug)]
pub struct Boom {
    pub position: Vec3,
    pub flash: Flash,
    pub shake: Shake,
    /// `World::steps` of the blast.
    pub step: u64,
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
    pub player: Character,
    pub previous_feet: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub walked: f32,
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
    pub booms: Vec<Boom>,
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
    /// (sound, position) of this and earlier steps not yet played.
    pub sounds: Vec<(usize, Vec3)>,
    pub checkpoint: bool,
    pub checkpoints: u32,
    pub notice: (&'static str, u32),
}

pub const INTERACTABLES: [&str; 9] =
    ["door", "pistol", "sword", "cup", "crate", "carried", "guard", "grenade", "barrel"];
pub const SOUND_QUEUE: usize = 64;

fn spawn<'a>(level: &'a Package, name: &str) -> Result<&'a VolumeRec, AngineError> {
    level
        .volumes
        .iter()
        .find(|v| v.kind == 1 && level.name(v.name) == name)
        .ok_or_else(|| fail("test_world.glb", format!("no spawn `{name}`"), "the names in game/assets/README.md"))
}

/// Rigid pose and scale of a node in the world.
pub fn node_pose(level: &Package, node: u32) -> (Mat4, Pose, Vec3) {
    let mut world = Mat4::IDENTITY;
    let mut at = node;
    while at != NONE {
        let n = &level.nodes[at as usize];
        world = Mat4::from_scale_rotation_translation(n.s.into(), Quat::from_array(n.r), n.t.into()) * world;
        at = n.parent;
    }
    let (scale, rotation, position) = world.to_scale_rotation_translation();
    (world, Pose::new(position, rotation), scale)
}

/// Box around the meshes of a node, in node space times its scale.
pub fn node_bounds(level: &Package, node: u32) -> Result<(Vec3, Vec3), AngineError> {
    let scale = node_pose(level, node).2;
    let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for i in level.instances.iter().filter(|i| i.node == node && i.flags & 2 == 0) {
        let m = &level.meshes[i.mesh as usize];
        min = min.min(Vec3::from(m.min) * scale);
        max = max.max(Vec3::from(m.max) * scale);
    }
    if min.x > max.x {
        let name = level.name(level.nodes[node as usize].name);
        return Err(fail("test_world.glb", format!("`{name}` has no mesh of its own"), "a mesh, not light_static"));
    }
    Ok((min, max))
}

fn corners(min: Vec3, max: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        Vec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        )
    })
}

fn prop(level: &Package, bodies: &mut Bodies, name: &str, density: f32) -> Result<Prop, AngineError> {
    let node = spawn(level, name)?.node;
    let (min, max) = node_bounds(level, node)?;
    let pose = node_pose(level, node).1;
    let desc = BodyDesc::dynamic(Shape::hull(&corners(min, max))?, density, pose)?;
    let body = Some(bodies.spawn(&desc).ok_or_else(|| fail(name, "no free body", "a larger pool"))?);
    Ok(Prop { node, body, desc })
}

fn statics(level: &Package) -> Result<StaticWorld, AngineError> {
    let (mut solids, mut triangles) = (Vec::new(), Vec::new());
    for c in &level.colliders {
        let (world, pose, scale) = node_pose(level, c.node);
        let points = &level.points[c.first_point as usize..(c.first_point + c.point_count) as usize];
        let size = Vec3::from(c.size);
        let shape = match c.kind {
            0 => Shape::cuboid(size * scale.abs())?,
            1 => Shape::sphere(size.x * scale.abs().max_element())?,
            2 => Shape::capsule(size.x * scale.x.abs().max(scale.z.abs()), 2.0 * size.y * scale.y.abs())?,
            3 => Shape::hull(&points.iter().map(|&p| Vec3::from(p) * scale).collect::<Vec<_>>())?,
            _ => {
                let indices = &level.collider_indices[c.first_index as usize..(c.first_index + c.index_count) as usize];
                for t in indices.as_chunks::<3>().0 {
                    let [a, b, d] = [t[0], t[1], t[2]].map(|i| world.transform_point3(Vec3::from(points[i as usize])));
                    triangles.push(Triangle::new(a, b, d));
                }
                continue;
            }
        };
        let centre = if c.kind == 3 { Vec3::ZERO } else { Vec3::from(c.center) };
        let centre = pose.position() + pose.rotation() * (centre * scale);
        let mut solid = Collider::new(solids.len() as u32, shape, Pose::new(centre, pose.rotation()));
        if level.name(level.nodes[c.node as usize].name) == "barrier" {
            solid.layers = BARRIER;
        }
        solids.push(solid);
    }
    Ok(StaticWorld::build(&triangles, &solids))
}

fn fractures(level: &Package, bodies: &mut Bodies) -> Result<(Fractures, Vec<u32>), Vec<AngineError>> {
    let one = |e| vec![e];
    let mut fractures = Fractures::new(64);
    let mut nodes = Vec::new();
    for (index, b) in level.breakables.iter().enumerate() {
        let material = Material::from_code(b.material)
            .ok_or_else(|| vec![fail("test_world.glb", format!("break material {}", b.material), "0..=5")])?;
        let pieces = &level.pieces[b.first_piece as usize..][..b.pieces as usize];
        let hulls: Vec<Vec<Vec3>> = pieces
            .iter()
            .map(|p| &level.hulls[p.first_hull as usize..][..p.hull_count as usize])
            .map(|h| h.iter().map(|&v| v.into()).collect())
            .collect();
        let records: Vec<Record> = pieces
            .iter()
            .enumerate()
            .map(|(i, p)| Record {
                mesh: b.first_piece + i as u32,
                hull: &hulls[i],
                center: p.center.into(),
                radius: p.radius,
                mass: p.mass,
                neighbours: p.neighbours,
            })
            .collect();
        let (min, max) = node_bounds(level, b.node).map_err(one)?;
        let shape = Shape::hull(&corners(min, max)).map_err(one)?;
        let pose = node_pose(level, b.node).1;
        let size = max - min;
        let mass: f32 = pieces.iter().map(|p| p.mass).sum();
        let desc = if b.anchor != 0 {
            BodyDesc::fixed(shape, pose)
        } else {
            BodyDesc::dynamic(shape, mass / (size.x * size.y * size.z), pose).map_err(one)?
        };
        let body = bodies.spawn(&desc).ok_or_else(|| vec![fail("breakable", "no free body", "a larger pool")])?;
        let definition = Definition {
            mesh: INTACT | index as u32,
            material,
            threshold: Some(b.threshold),
            anchors: b.anchor,
            break_event: (b.event != NONE).then(|| level.name(b.event)),
            pieces: &records,
        };
        fractures.add(bodies, body, definition)?;
        nodes.push(b.node);
    }
    Ok((fractures, nodes))
}

impl World {
    pub fn new(content: Arc<Content>) -> Result<World, Vec<AngineError>> {
        let one = |e: AngineError| vec![e];
        let level = &content.level;
        let mut bodies = Bodies::new(BodiesConfig { bodies: 256, contacts: 2048, ..BodiesConfig::default() });
        let statics = statics(level).map_err(one)?;

        let at = |name: &str| spawn(level, name).map(|v| Vec3::from(v.min));
        let config = CharacterConfig { walk_speed: WALK_SPEED, ..CharacterConfig::default() };
        let feet = at("player").map_err(one)?;
        let player = Character::new(config, feet, &mut bodies).map_err(one)?;

        bodies.set_material(GRENADE_SURFACE, angine_engine::physics::Material { friction: 0.7, bounce: 0.45 });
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

        // The door hangs on the low-x edge and keeps a 2 cm gap to floor and frame.
        let node = spawn(level, "door_01").map_err(one)?.node;
        let (min, max) = node_bounds(level, node).map_err(one)?;
        let pose = node_pose(level, node).1;
        let gap = Vec3::new(0.02, 0.02, 0.0);
        let shape = Shape::hull(&corners(min + gap, max - gap)).map_err(one)?;
        let desc = BodyDesc::dynamic(shape, 300.0, pose).map_err(one)?;
        let body = bodies.spawn(&desc).ok_or_else(|| vec![fail("door_01", "no free body", "a larger pool")])?;
        // Pivot on the face it swings towards: about the middle, the back edge would hit the frame.
        let anchor = pose.position() + pose.rotation() * Vec3::new(min.x, (min.y + max.y) * 0.5, min.z);
        let joint = JointDesc::hinge(anchor, pose.rotation() * Vec3::Y)
            .limits(Radians::from_degrees(0.0), Radians::from_degrees(DOOR_ANGLE));
        let hinge = bodies.join(body, None, joint).map_err(one)?;
        bodies.set_motor(hinge, -1.5, 600.0);
        let door = Prop { node, body: Some(body), desc };

        let mut targets = Vec::new();
        for i in 1..=3 {
            let name = format!("target_{i:02}");
            let node = spawn(level, &name).map_err(one)?.node;
            let (min, max) = node_bounds(level, node).map_err(one)?;
            let base = node_pose(level, node).1;
            let desc = BodyDesc::kinematic(Shape::hull(&corners(min, max)).map_err(one)?, base);
            let body = bodies.spawn(&desc);
            let pivot = base.position() + base.rotation() * Vec3::new(0.0, min.y, 0.0);
            targets.push(Target { prop: Prop { node, body, desc }, base, pivot, left: 0, hits: 0 });
        }
        let items = ITEMS
            .iter()
            .map(|n| prop(level, &mut bodies, &format!("item_{n}"), 400.0).map_err(one))
            .collect::<Result<Vec<_>, _>>()?;
        let item_shapes = items
            .iter()
            .map(|p| node_bounds(level, p.node).and_then(|(min, max)| Shape::hull(&corners(min, max))).map_err(one))
            .collect::<Result<Vec<_>, _>>()?;

        let (fractures, breakables) = fractures(level, &mut bodies)?;

        let person = &content.person;
        let actions: Vec<(&str, f32)> = person.character.actions().iter().map(|a| (a.name(), a.seconds())).collect();
        let names = Names { characters: &[CharacterNames { name: "person", actions: &actions }], noises: &["shot"] };
        let spawns: Vec<(&str, Vec3)> =
            level.volumes.iter().filter(|v| v.kind == 1).map(|v| (level.name(v.name), v.min.into())).collect();
        let set = NpcSet::load_dir_with(content.data.join("npcs"), &names, &spawns)?;
        let mut npcs = Npcs::new(set, &mut bodies).map_err(one)?;
        npcs.log = false;
        let guard = npcs.id("npc_guard").ok_or_else(|| vec![fail("npcs", "no npc_guard", "npc_guard.ron")])?;
        let idle = person.character.action("idle").ok_or_else(|| vec![fail("person.ron", "no idle", "idle")])?;
        let actors = (0..npcs.len())
            .map(|i| NpcActor {
                player: Player::new(i as u32, idle),
                action: u16::MAX,
                previous: (npcs.position(i), npcs.anim(i).yaw),
                dead: false,
            })
            .collect();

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
        let angine_engine::combat::ActionDef::Melee(blade) = item("sword").action else {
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
            previous_feet: feet,
            player,
            yaw: 0.0,
            pitch: 0.0,
            walked: 0.0,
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
            booms: Vec::with_capacity(BOOMS),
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
            sounds: Vec::with_capacity(SOUND_QUEUE),
            checkpoint: false,
            checkpoints: 0,
            notice: ("", 0),
            bodies,
            content,
        })
    }

    pub fn eye(&self) -> Vec3 {
        self.player.position + Vec3::Y * self.player.eye_height(1.0)
    }

    pub fn view(&self) -> Quat {
        Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(self.pitch)
    }

    /// The hands' model matrix for an eye there. What is drawn and what a blade sweeps.
    pub fn hands_matrix(&self, eye: Vec3) -> Mat4 {
        let view = self.view();
        Mat4::from_rotation_translation(view, eye + view * HANDS_AT) * self.content.hands.armature
    }

    /// Choices of the running dialogue, for the UI.
    pub fn choice(&self, i: usize) -> Option<Choice<'_>> {
        let c = self.story.choices().get(i)?;
        Some(Choice { label: self.story.text(c.line), disabled: c.disabled.map(|l| self.story.text(l)) })
    }

    pub fn sound(&mut self, sound: usize, at: Vec3) {
        if self.sounds.len() < SOUND_QUEUE {
            self.sounds.push((sound, at));
        }
    }
}
