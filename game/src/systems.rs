//! One fixed step, as scheduler systems in the order they run.

use glam::{Mat4, Quat, Vec3};
use story_engine::anim::Update;
use story_engine::combat::{BlastScene, Item, WeaponInput, WeaponState};
use story_engine::core::pool::WhenFull;
use story_engine::core::system::{Rate, Scheduler, StepContext, System, SystemSpec};
use story_engine::fps::hands::{self, ThrowKeys, ThrowParts};
use story_engine::fps::level::drive_door;
use story_engine::fps::{Pad, Throw, people};
use story_engine::npc::NpcInput;
use story_engine::physics::{Bodies, Filter, Layers, ObjectId, Pose, Scene, Shape};
use story_engine::render::Camera;
use story_engine::story::{Input, StoryEvent};

use crate::content::{BLAST, Content, EVENTS, GRENADE, ITEMS};
use crate::world::{CRATES, GRENADE_SURFACE, TARGET_STEPS, Thing, Toss, World};

const REACH: f32 = 2.6;
pub const STEP: usize = 1;
const HIT: usize = 2;
const DOOR: usize = 7;
const CLICK: usize = 8;
/// Effect indices started with every blast, besides the explosive's own.
const SMOKE: usize = 7;
const BLAST_DUST: usize = 8;

/// The step's input; `content` is a clone of the world's, so that the world stays free to change.
fn pad<'a>(content: &'a Content, w: &World) -> Pad<'a> {
    Pad { map: &content.map, input: w.input }
}

/// The end of the pistol's barrel in the space of the hand socket. The model has no muzzle node: these are
/// its bore height and front face.
const MUZZLE: Vec3 = Vec3::new(0.0, 0.05, -0.185);

/// The camera particles are culled, sorted and faded by. A fixed 16:9, so the simulation does not depend on
/// the window.
pub fn camera(eye: Vec3, view: Quat) -> Camera {
    Camera::perspective(eye, eye + view * Vec3::NEG_Z, view * Vec3::Y, 1.2, 16.0 / 9.0, 0.05, 200.0)
}

struct PhysicsSystem;
impl System<World> for PhysicsSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "physics",
        budget_us: 3000,
        rate: Rate::EveryStep,
        capacity: 256,
        when_full: WhenFull::Reject,
    };
    fn run(&mut self, w: &mut World, _: StepContext) {
        let content = w.content.clone();
        let pad = pad(&content, w);
        w.walker.look(pad);

        for t in &mut w.targets {
            if t.left > 0 {
                t.left -= 1;
                // Falls back quickly, stands up slowly.
                let done = (TARGET_STEPS - t.left) as f32;
                let tilt = if done < 10.0 { done / 10.0 } else { t.left as f32 / (TARGET_STEPS - 10) as f32 };
                let turn = Quat::from_axis_angle(t.base.rotation() * Vec3::X, -1.2 * tilt);
                let position = t.pivot + turn * (t.base.position() - t.pivot);
                if let Some(h) = t.prop.body {
                    w.bodies.move_kinematic(h, Pose::new(position, turn * t.base.rotation()));
                }
            } else if let Some(h) = t.prop.body {
                w.bodies.move_kinematic(h, t.base);
            }
        }
        if let Some(h) = w.carried.and_then(|i| w.crates[i].body) {
            hands::carry(&mut w.bodies, h, w.walker.eye(), w.walker.yaw, w.walker.pitch);
        }
        drive_door(&mut w.bodies, w.hinge, w.door_open);
        w.bodies.step(&w.statics, &mut w.impacts);

        if w.walker.walk(pad, &w.statics, &mut w.bodies) {
            w.sound(STEP, w.walker.player.position);
        }

        people::remember(&mut w.actors, &w.npcs);
        let view = NpcInput { player: w.walker.player.position, view: w.eye(), view_dir: w.view() * Vec3::NEG_Z };
        w.npcs.step(&w.statics, &mut w.bodies, &view);
    }
}

struct CombatSystem;
impl CombatSystem {
    fn weapons(w: &mut World) {
        // A handle of its own: the items stay borrowed while the world changes.
        let content = w.content.clone();
        let pad = pad(&content, w);
        // Slot keys answer a dialogue while one offers choices.
        let slot = hands::slot_key(pad, &["slot1", "slot2", "slot3", "slot4"]);
        if let Some(i) = slot.filter(|&i| w.choices == 0 && w.owned[i]) {
            w.wanted = Some(i);
        }
        // The wheel walks the choices of a dialogue, else the items carried.
        let turn = hands::wheel(pad);
        if turn != 0 {
            if w.choices > 0 {
                w.choice_focus = (w.choice_focus as i32 + turn).rem_euclid(w.choices as i32) as usize;
            } else if let Some(i) = hands::next_owned(&w.owned, w.wanted, turn) {
                w.wanted = Some(i);
            }
        }
        if pad.pressed("drop") {
            drop_item(w);
        }
        let (markers, release) = hands::markers(&mut w.anim_events, &EVENTS);
        hands::switch(&mut w.current, w.wanted, &w.weapons);
        let armed = w.carried.is_none();
        for i in 0..ITEMS.len() {
            let item: &Item = content.items.get(ITEMS[i]).expect("checked by Content::load");
            let mine = w.current == Some(i);
            let keep = mine && w.wanted == Some(i);
            let input = WeaponInput {
                draw: keep && w.weapons[i].state() == WeaponState::Holstered,
                holster: !keep && w.weapons[i].state() != WeaponState::Holstered,
                // The grenade's use is `toss`, not the weapon's.
                use_pressed: keep && armed && i != GRENADE && pad.pressed("fire"),
                use_held: keep && armed && i != GRENADE && pad.held("fire"),
                reload: keep && pad.pressed("reload"),
                markers: if mine { markers } else { Default::default() },
            };
            let out = w.weapons[i].step(item, input);
            let eye = w.eye();
            if let Some(state) = out.entered.filter(|_| mine)
                && let Some(sound) = hands::enter(&mut w.hands, &content.hands.character, item, state)
            {
                w.sound(usize::from(sound), eye);
            }
            if out.dry
                && let Some(s) = item.sound(story_engine::combat::SoundName::Dry)
            {
                w.sound(usize::from(s), eye);
            }
            if out.fire {
                let kick = w.weapons[i].recoil();
                let aim =
                    Quat::from_rotation_y(w.walker.yaw + kick.yaw) * Quat::from_rotation_x(w.walker.pitch + kick.pitch);
                let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
                let me = Bodies::object(w.walker.player.body());
                w.ballistics.fire(scene, item, eye, aim * Vec3::NEG_Z, me, &mut w.damage);
                w.npcs.noise(0, eye, 20.0);
                let _ = w.flash.start(content.effects[0].clone(), MUZZLE, w.steps);
            }
            if i == 1 {
                let blade = w.melee.blade(hand(w, eye));
                let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
                let me = Bodies::object(w.walker.player.body());
                w.melee.step(scene, blade, mine && out.swing_started, mine && out.swinging, me, &mut w.damage);
            }
        }
        toss(w, release);
    }

    fn damage(w: &mut World) {
        let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
        w.ballistics.step(scene, &mut w.damage);
        blasts(w);
        while let Some(d) = w.damage.drain().next() {
            // A blast has its own sound and dust, and sets off other charges itself.
            let part = w.bodies.handle(d.target).and_then(|h| w.fractures.part(h));
            if d.kind != BLAST {
                if part.is_none() {
                    w.sound(HIT, d.point);
                    let _ = w.particles.start(w.content.effects[1].clone(), d.point, w.steps ^ 1);
                }
                w.explosives.damage(&w.bodies, &d);
            }
            if w.npcs.npc_of(d.target).is_some() {
                w.npcs.damage(&d, &mut w.bodies);
                continue;
            }
            if let Some(t) = w.targets.iter_mut().find(|t| is(t.prop.body, d.target)) {
                if t.left == 0 {
                    t.left = TARGET_STEPS;
                    t.hits += 1;
                }
                continue;
            }
            if w.fractures.damage(&mut w.bodies, &d, 0.35) {
                continue;
            }
            // Hit but not broken: it sounds and dusts like what it is made of.
            if d.kind != BLAST
                && let Some((material, _)) = part
            {
                let (effect, sound) = w.content.materials[material as usize];
                w.sound(sound, d.point);
                let _ = w.particles.start(w.content.effects[effect].clone(), d.point, w.steps ^ 1);
            }
            if let Some(h) = w.bodies.handle(d.target) {
                w.bodies.apply_impulse(h, d.direction * d.impulse, d.point);
            }
        }
        while let Some(impact) = w.impacts.drain().next() {
            w.fractures.impact(&mut w.bodies, &impact, 0.3);
        }
        w.fractures.step(&mut w.bodies);
        while let Some(e) = w.fractures.events.drain().next() {
            if e.effect == story_engine::fracture::Effect::Break {
                let (effect, sound) = w.content.materials[e.material as usize];
                w.sound(sound, e.point);
                let _ = w.particles.start(w.content.effects[effect].clone(), e.point, w.steps ^ 2);
            }
        }
    }
}

/// Impacts and blasts, before the damage queue is drained and before `fractures.step`.
fn blasts(w: &mut World) {
    for hit in w.impacts.pending_events() {
        w.explosives.impact(&w.bodies, hit);
    }
    let push = w.explosives.step(BlastScene {
        world: &w.statics,
        bodies: &mut w.bodies,
        fractures: &mut w.fractures,
        damage: &mut w.damage,
        player: Bodies::object(w.walker.player.body()),
    });
    w.walker.player.knock(push);
    let now = w.steps;
    w.booms.expire(now);
    for n in 0..w.explosives.blasts().len() {
        let b = w.explosives.blasts()[n];
        w.booms.add(&b, now);
        w.sound(usize::from(b.sound), b.position);
        w.npcs.noise(0, b.position, 40.0);
        for (k, effect) in [usize::from(b.effect), SMOKE, BLAST_DUST].into_iter().enumerate() {
            let seed = now ^ ((n * 3 + k) as u64) << 8;
            let _ = w.particles.start(w.content.effects[effect].clone(), b.position, seed);
        }
    }
    // A barrel that went off in the hands.
    let gone = |h| w.bodies.get(h).is_none();
    if w.carried.is_some_and(|i| w.crates[i].body.is_none_or(gone)) {
        w.carried = None;
    }
}

fn toss(w: &mut World, release: bool) {
    let content = w.content.clone();
    let pad = pad(&content, w);
    let keys = ThrowKeys {
        in_hand: w.current == Some(GRENADE) && w.wanted == Some(GRENADE) && w.carried.is_none(),
        ready: w.weapons[GRENADE].state() == WeaponState::Idle,
        pressed: pad.pressed("fire"),
        held: pad.held("fire"),
        release,
    };
    let grenade = Throw {
        kind: content.explosives.id("grenade").expect("checked by Content::load"),
        speed: 11.0,
        loft: 1.5,
        recover: 18,
        surface: GRENADE_SURFACE,
        hold_clip: "grenade_hold",
        throw_clip: "grenade_throw",
        idle_clip: "grenade_idle",
    };
    let (eye, view) = (w.eye(), w.view());
    let parts = ThrowParts {
        statics: &w.statics,
        explosives: &mut w.explosives,
        bodies: &mut w.bodies,
        hands: &mut w.hands,
        character: &content.hands.character,
        owner: Bodies::object(w.walker.player.body()),
        eye,
        yaw: w.walker.yaw,
        view,
        body: &w.items[GRENADE].desc,
    };
    w.toss = grenade.step(w.toss, keys, &mut w.grenades, parts);
    // The last one is gone: an empty hand.
    if w.grenades == 0 && w.toss == Toss::Ready && w.owned[GRENADE] {
        w.owned[GRENADE] = false;
        if w.current == Some(GRENADE) {
            (w.current, w.wanted) = (None, None);
            hands::play(&mut w.hands, &content.hands.character, "idle");
        }
    }
}

fn is(body: Option<story_engine::core::pool::Handle<story_engine::physics::Body>>, object: ObjectId) -> bool {
    body.is_some_and(|h| Bodies::object(h) == object)
}

impl System<World> for CombatSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "combat",
        budget_us: 1000,
        rate: Rate::EveryStep,
        capacity: 128,
        when_full: WhenFull::Reject,
    };
    fn run(&mut self, w: &mut World, _: StepContext) {
        Self::weapons(w);
        Self::damage(w);
    }
}

/// World matrix of the right hand's socket, as of the last step's pose.
fn hand(w: &World, eye: Vec3) -> Mat4 {
    hands::socket(&w.content.hands.skeleton, &w.palette, w.hands_matrix(eye))
}

fn drop_item(w: &mut World) {
    let Some(i) = w.current.filter(|&i| w.owned[i]) else { return };
    let ahead = w.view() * Vec3::NEG_Z;
    let mut desc = w.items[i].desc.clone();
    // Pointing down, even a sword fits inside the player's own capsule. From there the whole item moves
    // out and stops short of the first thing in the way.
    let turn = Quat::from_rotation_y(w.walker.yaw) * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let from = w.eye() - Vec3::Y * 0.2;
    let me = Bodies::object(w.walker.player.body());
    let reach = hands::reach(&w.statics, &w.bodies, me, &w.item_shapes[i], Pose::new(from, turn), ahead, 0.7);
    desc.pose = Pose::new(from + ahead * reach, turn);
    desc.velocity = ahead * 2.0;
    desc.fast = true;
    w.items[i].body = w.bodies.spawn(&desc);
    if w.items[i].body.is_some() {
        w.owned[i] = false;
        (w.current, w.wanted) = (None, None);
        hands::play(&mut w.hands, &w.content.hands.character, "idle");
    }
}

/// What the player looks at and can use.
fn focus(w: &World) -> Option<(Thing, f32)> {
    let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
    let me = Filter { layers: Layers::ALL, exclude: Some(Bodies::object(w.walker.player.body())) };
    let ball = Shape::sphere(0.08).expect("a positive radius");
    let hit = scene.sweep(&ball, Pose::at(w.eye()), w.view() * Vec3::NEG_Z, REACH, me)?;
    let o = hit.object;
    let thing = if is(w.door.body, o) {
        Thing::Door
    } else if let Some(i) = w.items.iter().position(|p| is(p.body, o)) {
        Thing::Item(i)
    } else if let Some(i) = w.crates.iter().position(|p| is(p.body, o)) {
        Thing::Crate(i)
    } else if w.npcs.npc_of(o) == Some(w.guard) {
        Thing::Guard
    } else {
        return None;
    };
    Some((thing, hit.distance))
}

struct StorySystem;
impl System<World> for StorySystem {
    const SPEC: SystemSpec =
        SystemSpec { name: "story", budget_us: 500, rate: Rate::EveryStep, capacity: 256, when_full: WhenFull::Reject };
    fn run(&mut self, w: &mut World, _: StepContext) {
        let content = w.content.clone();
        let pad = pad(&content, w);
        let ids = w.interactables;
        let seen = if w.carried.is_some() { None } else { focus(w) };
        let look = if w.carried.is_some() {
            Some((ids[5], 0.5))
        } else {
            seen.map(|(thing, distance)| {
                let slot = match thing {
                    Thing::Door => 0,
                    Thing::Item(i) => item_slot(i),
                    Thing::Crate(i) => crate_slot(i),
                    Thing::Guard => 6,
                };
                (ids[slot], distance)
            })
        };
        let key = hands::slot_key(pad, &["slot1", "slot2", "slot3"]);
        let focused = (w.choices > 0 && pad.pressed("use")).then_some(w.choice_focus);
        let choose = key.or(focused).filter(|&i| i < w.choices);
        let input =
            Input { player: w.walker.player.position.to_array(), look, use_held: pad.held("use"), choose, skip: false };
        w.npcs.report(&mut w.story);
        w.story.step(&input);
        w.story_events.clear();
        w.story_events.extend(w.story.events.drain());
        for n in 0..w.story_events.len() {
            let event = w.story_events[n];
            w.npcs.handle(&event);
            match event {
                StoryEvent::Prompt { line, disabled, .. } => w.prompt = Some((line, disabled)),
                StoryEvent::PromptHidden => w.prompt = None,
                StoryEvent::Checkpoint(_) => w.checkpoint = true,
                StoryEvent::Interacted(id) => interact(w, id, seen.map(|s| s.0)),
                _ => {}
            }
        }
        let count = w.story.choices().len();
        if count != w.choices || choose.is_some() {
            w.choice_focus = 0;
        }
        w.choices = count;
        w.notice.1 = w.notice.1.saturating_sub(1);
    }
}

/// Index into `INTERACTABLES` of an item and of a crate or barrel.
fn item_slot(i: usize) -> usize {
    if i == GRENADE { 7 } else { 1 + i }
}
fn crate_slot(i: usize) -> usize {
    if i < CRATES { 4 } else { 8 }
}

fn interact(w: &mut World, id: u16, seen: Option<Thing>) {
    let ids = w.interactables;
    if id == ids[5] {
        // A crate held perfectly still has fallen asleep, and would hang in the air.
        if let Some(h) = w.carried.take().and_then(|i| w.crates[i].body) {
            w.bodies.wake(h);
        }
        return;
    }
    match seen {
        Some(Thing::Door) if id == ids[0] => {
            w.door_open = !w.door_open;
            w.sound(DOOR, w.eye());
        }
        Some(Thing::Item(i)) if id == ids[item_slot(i)] => {
            if let Some(h) = w.items[i].body.take() {
                w.bodies.despawn(h);
                w.owned[i] = true;
                w.wanted = Some(i);
                w.sound(CLICK, w.eye());
            }
        }
        Some(Thing::Crate(i)) if id == ids[crate_slot(i)] => w.carried = Some(i),
        _ => {}
    }
}

struct EffectsSystem;
impl System<World> for EffectsSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "effects",
        budget_us: 1500,
        rate: Rate::EveryStep,
        capacity: 4096,
        when_full: WhenFull::Skip,
    };
    fn run(&mut self, w: &mut World, _: StepContext) {
        // With the camera, not the eye alone: dust out of view is dropped.
        let camera = camera(w.eye(), w.view());
        w.particles.step(&camera);
        w.flash.step(Vec3::ZERO);
    }
}

struct AnimSystem;
impl System<World> for AnimSystem {
    const SPEC: SystemSpec =
        SystemSpec { name: "anim", budget_us: 300, rate: Rate::EveryStep, capacity: 64, when_full: WhenFull::Reject };
    fn run(&mut self, w: &mut World, _: StepContext) {
        // Hand markers are read by the weapons in the next step; people's markers are not used.
        w.hands.step(Update::Full, &mut w.anim_events);
        w.hands.render(1.0, &mut w.palette);
        let foot = EVENTS.iter().position(|&e| e == "foot");
        people::animate(&mut w.actors, &w.npcs, &w.content.person, &mut w.people_events, foot, STEP, &mut w.sounds);
        // This game needs none of them.
        w.npcs.events.drain().for_each(drop);
    }
}

pub fn scheduler() -> Scheduler<World> {
    let mut s = Scheduler::new();
    s.add_system(PhysicsSystem).expect("unique names, valid specs");
    s.add_system(CombatSystem).expect("unique names, valid specs");
    s.add_system(StorySystem).expect("unique names, valid specs");
    s.add_system(EffectsSystem).expect("unique names, valid specs");
    s.add_system(AnimSystem).expect("unique names, valid specs");
    s
}
