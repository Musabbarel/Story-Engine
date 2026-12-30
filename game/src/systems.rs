//! One fixed step, as scheduler systems in the order they run.

use angine_engine::anim::{LookAt, Update};
use angine_engine::combat::{BlastScene, ClipName, Item, Marker, SoundName, WeaponInput, WeaponState};
use angine_engine::core::pool::WhenFull;
use angine_engine::core::system::{Rate, Scheduler, StepContext, System, SystemSpec};
use angine_engine::npc::{NpcEvent, NpcInput};
use angine_engine::physics::{Bodies, CharacterInput, Filter, Layers, ObjectId, Pose, Scene, Shape};
use angine_engine::render::Camera;
use angine_engine::story::{Input, StoryEvent};
use glam::{Mat4, Quat, Vec2, Vec3};

use crate::content::{BLAST, EVENTS, GRENADE, ITEMS};
use crate::world::{BOOMS, Boom, CRATES, GRENADE_SURFACE, RUN_SPEED, TARGET_STEPS, Thing, Toss, WALK_SPEED, World};

/// Radians per look unit (a mouse pixel).
pub const LOOK: f32 = 0.0025;
/// Radians per second with the look stick all the way.
pub(crate) const STICK: f32 = 2.8;
const REACH: f32 = 2.6;
/// Newton metres that hold the shut door. A carried crate brings about 12 000.
const LATCH: f32 = 1e6;
pub const STEP: usize = 1;
const HIT: usize = 2;
const DOOR: usize = 7;
const CLICK: usize = 8;
/// Effect indices started with every blast, besides the explosive's own.
const SMOKE: usize = 7;
const BLAST_DUST: usize = 8;
/// Metres per second along the view, and the lift on top.
const THROW: f32 = 11.0;
const LOFT: f32 = 1.5;
/// Steps from the release to the next grenade: the rest of the clip.
const RECOVER: u8 = 18;

fn held(w: &World, name: &str) -> bool {
    w.content.map.action(name).is_some_and(|a| w.input.held(a))
}

fn pressed(w: &World, name: &str) -> bool {
    w.content.map.action(name).is_some_and(|a| w.input.pressed(a))
}

fn released(w: &World, name: &str) -> bool {
    w.content.map.action(name).is_some_and(|a| w.input.released(a))
}

fn axis(w: &World, name: &str) -> f32 {
    w.content.map.axis(name).map_or(0.0, |a| w.input.axis(a))
}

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
        w.yaw -= axis(w, "look_x") * LOOK + axis(w, "stick_x") * STICK / 60.0;
        w.yaw = (w.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        w.pitch = (w.pitch - axis(w, "look_y") * LOOK + axis(w, "stick_y") * STICK / 60.0).clamp(-1.5, 1.5);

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
            // Never into the floor or behind the head, however far the player looks down or up.
            let look = Quat::from_rotation_y(w.yaw) * Quat::from_rotation_x(w.pitch.clamp(-0.4, 0.6));
            let hold = w.eye() + look * Vec3::new(0.0, -0.25, -1.3);
            if let Some(b) = w.bodies.get(h) {
                let velocity = ((hold - b.center()) * 12.0).clamp_length_max(8.0);
                w.bodies.set_velocity(h, velocity, Vec3::ZERO);
            }
        }
        // Shut means latched: only the use key opens it, not a crate rammed into it.
        let angle = w.bodies.hinge_angle(w.hinge).unwrap_or(0.0);
        let (speed, torque) = match w.door_open {
            true => (1.5, 600.0),
            // Pulled back to zero: standing still alone would creep under a steady push.
            false if angle < 0.02 => (-30.0 * angle, LATCH),
            false => (-1.5, 600.0),
        };
        w.bodies.set_motor(w.hinge, speed, torque);
        w.bodies.step(&w.statics, &mut w.impacts);

        let forward = Vec2::new(-w.yaw.sin(), -w.yaw.cos());
        let right = Vec2::new(w.yaw.cos(), -w.yaw.sin());
        let wish = (right * axis(w, "move_x") + forward * axis(w, "move_y")).clamp_length_max(1.0);
        w.player.set_walk_speed(if held(w, "run") { RUN_SPEED } else { WALK_SPEED });
        let input = CharacterInput {
            walk: wish,
            jump: pressed(w, "jump"),
            jump_released: released(w, "jump"),
            crouch: held(w, "crouch"),
        };
        w.previous_feet = w.player.position;
        w.player.step(&w.statics, &mut w.bodies, input);
        if w.player.ground().is_some() {
            w.walked += w.previous_feet.distance(w.player.position);
            if w.walked > 0.8 {
                w.walked = 0.0;
                w.sound(STEP, w.player.position);
            }
        }

        for (i, a) in w.actors.iter_mut().enumerate() {
            a.previous = (w.npcs.position(i), w.npcs.anim(i).yaw);
        }
        let view = NpcInput { player: w.player.position, view: w.eye(), view_dir: w.view() * Vec3::NEG_Z };
        w.npcs.step(&w.statics, &mut w.bodies, &view);
    }
}

struct CombatSystem;
impl CombatSystem {
    fn weapons(w: &mut World) {
        // Slot keys answer a dialogue while one offers choices.
        let slot = ["slot1", "slot2", "slot3", "slot4"].iter().position(|n| pressed(w, n));
        if let Some(i) = slot.filter(|&i| w.choices == 0 && w.owned[i]) {
            w.wanted = Some(i);
        }
        // The wheel walks the choices of a dialogue, else the items carried.
        let turn = i32::from(pressed(w, "next_item")) - i32::from(pressed(w, "previous_item"));
        if turn != 0 {
            if w.choices > 0 {
                w.choice_focus = (w.choice_focus as i32 + turn).rem_euclid(w.choices as i32) as usize;
            } else {
                next_item(w, turn);
            }
        }
        if pressed(w, "drop") {
            drop_item(w);
        }
        // A handle of its own: the items stay borrowed while the world changes.
        let content = w.content.clone();
        let mut markers = angine_engine::combat::Markers::NONE;
        let mut release = false;
        for e in w.anim_events.drain() {
            release |= EVENTS.get(e.event) == Some(&"release");
            if let Some(m) = EVENTS.get(e.event).and_then(|n| Marker::from_name(n)) {
                markers.insert(m);
            }
        }
        // A new weapon is drawn once the old one is away, and one taken back once its cut-off use is over.
        let away = |i: Option<usize>| i.is_none_or(|i| w.weapons[i].state() == WeaponState::Holstered);
        if w.wanted != w.current && away(w.current) && away(w.wanted) {
            w.current = w.wanted;
        }
        let armed = w.carried.is_none();
        for i in 0..ITEMS.len() {
            let item: &Item = content.items.get(ITEMS[i]).expect("checked by Content::load");
            let mine = w.current == Some(i);
            let keep = mine && w.wanted == Some(i);
            let input = WeaponInput {
                draw: keep && w.weapons[i].state() == WeaponState::Holstered,
                holster: !keep && w.weapons[i].state() != WeaponState::Holstered,
                // The grenade's use is `toss`, not the weapon's.
                use_pressed: keep && armed && i != GRENADE && pressed(w, "fire"),
                use_held: keep && armed && i != GRENADE && held(w, "fire"),
                reload: keep && pressed(w, "reload"),
                markers: if mine { markers } else { Default::default() },
            };
            let out = w.weapons[i].step(item, input);
            let eye = w.eye();
            if let Some(state) = out.entered.filter(|_| mine) {
                let (clip, sound) = match state {
                    WeaponState::Drawing => (Some(ClipName::Draw), Some(SoundName::Draw)),
                    WeaponState::Idle => (Some(ClipName::Idle), None),
                    WeaponState::Using => (Some(ClipName::Use), Some(SoundName::Use)),
                    WeaponState::Reloading => (Some(ClipName::Reload), Some(SoundName::Reload)),
                    WeaponState::Holstering => (Some(ClipName::Holster), Some(SoundName::Holster)),
                    WeaponState::Holstered => (None, None),
                };
                let actions = content.hands.character.actions();
                // No draw or holster clip: blend to the item's idle, or to empty hands.
                let clip = clip.and_then(|c| match c {
                    ClipName::Draw => item.clip(c).or_else(|| item.clip(ClipName::Idle)),
                    _ => item.clip(c),
                });
                let action = match clip {
                    Some(a) => actions.get(usize::from(a)),
                    None => content.hands.character.action("idle"),
                };
                if let Some(a) = action {
                    w.hands.play(a);
                }
                if let Some(s) = sound.and_then(|s| item.sound(s)) {
                    w.sound(usize::from(s), eye);
                }
            }
            if out.dry
                && let Some(s) = item.sound(SoundName::Dry)
            {
                w.sound(usize::from(s), eye);
            }
            if out.fire {
                let kick = w.weapons[i].recoil();
                let aim = Quat::from_rotation_y(w.yaw + kick.yaw) * Quat::from_rotation_x(w.pitch + kick.pitch);
                let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
                let me = Bodies::object(w.player.body());
                w.ballistics.fire(scene, item, eye, aim * Vec3::NEG_Z, me, &mut w.damage);
                w.npcs.noise(0, eye, 20.0);
                // The end of the barrel, in the space of the hand socket.
                let muzzle = hand(w, eye).transform_point3(Vec3::new(0.0, 0.05, -0.17));
                let _ = w.particles.start(content.effects[0].clone(), muzzle, w.steps);
            }
            if i == 1 {
                let blade = w.melee.blade(hand(w, eye));
                let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
                let me = Bodies::object(w.player.body());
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
            if d.kind != BLAST {
                w.sound(HIT, d.point);
                let _ = w.particles.start(w.content.effects[1].clone(), d.point, w.steps ^ 1);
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
            if let Some(h) = w.bodies.handle(d.target) {
                w.bodies.apply_impulse(h, d.direction * d.impulse, d.point);
            }
        }
        while let Some(impact) = w.impacts.drain().next() {
            w.fractures.impact(&mut w.bodies, &impact, 0.3);
        }
        w.fractures.step(&mut w.bodies);
        while let Some(e) = w.fractures.events.drain().next() {
            if e.effect == angine_engine::fracture::Effect::Break {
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
        player: Bodies::object(w.player.body()),
    });
    w.player.knock(push);
    let now = w.steps;
    w.booms.retain(|b| ((now - b.step) as f32) < b.flash.seconds.max(b.shake.seconds) * 60.0);
    for n in 0..w.explosives.blasts().len() {
        let b = w.explosives.blasts()[n];
        if w.booms.len() == BOOMS {
            w.booms.remove(0);
        }
        w.booms.push(Boom { position: b.position, flash: b.flash, shake: b.shake, step: now });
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

/// The hand's place for a held or leaving grenade: ahead of the eye by the yaw alone, outside the player's
/// capsule wherever the view points, and short of a wall.
fn throw_from(w: &World) -> Vec3 {
    let ahead = Quat::from_rotation_y(w.yaw) * Vec3::NEG_Z;
    let from = w.eye() - Vec3::Y * 0.1;
    let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
    let me = Filter { layers: Layers::ALL, exclude: Some(Bodies::object(w.player.body())) };
    let ball = Shape::sphere(0.06).expect("a positive radius");
    let reach = scene.sweep(&ball, Pose::at(from), ahead, 0.45, me).map_or(0.45, |h| (h.distance - 0.02).max(0.0));
    from + ahead * reach
}

/// Hold `fire` to draw back, let go to throw.
fn toss(w: &mut World, release: bool) {
    let in_hand = w.current == Some(GRENADE) && w.wanted == Some(GRENADE) && w.carried.is_none();
    let ready = w.weapons[GRENADE].state() == WeaponState::Idle;
    let play = |w: &mut World, name: &str| {
        if let Some(a) = w.content.hands.character.action(name) {
            w.hands.play(a);
        }
    };
    w.toss = match w.toss {
        Toss::Ready if in_hand && ready && w.grenades > 0 && pressed(w, "fire") => {
            let kind = w.explosives.set().id("grenade").expect("checked by Content::load");
            match w.explosives.hold(kind, Bodies::object(w.player.body()), throw_from(w)) {
                Some(charge) => {
                    play(w, "grenade_hold");
                    Toss::Drawn(charge)
                }
                None => Toss::Ready,
            }
        }
        // Put away before it left the hand: the pin is still in.
        Toss::Drawn(charge) | Toss::Swinging(charge) if !in_hand => {
            w.explosives.remove(charge, &mut w.bodies);
            Toss::Ready
        }
        Toss::Drawn(charge) if !held(w, "fire") => {
            play(w, "grenade_throw");
            Toss::Swinging(charge)
        }
        Toss::Swinging(charge) if release => {
            let from = throw_from(w);
            let view = w.view();
            let mut desc = w.items[GRENADE].desc.clone();
            desc.pose = Pose::new(from, view);
            desc.velocity = view * Vec3::NEG_Z * THROW + Vec3::Y * LOFT;
            desc.spin = view * Vec3::X * -8.0;
            desc.spin_damping = 0.6;
            desc.surface = GRENADE_SURFACE;
            if w.explosives.throw(charge, &mut w.bodies, &desc) {
                w.grenades -= 1;
                Toss::Recover(RECOVER)
            } else {
                // No free body: the grenade stays.
                w.explosives.remove(charge, &mut w.bodies);
                play(w, "grenade_idle");
                Toss::Ready
            }
        }
        Toss::Recover(_) if !in_hand => Toss::Ready,
        Toss::Recover(0) => {
            play(w, "grenade_idle");
            Toss::Ready
        }
        Toss::Recover(n) => Toss::Recover(n - 1),
        other => other,
    };
    if let Toss::Drawn(charge) | Toss::Swinging(charge) = w.toss {
        w.explosives.carry(charge, throw_from(w));
    }
    // The last one is gone: an empty hand.
    if w.grenades == 0 && w.toss == Toss::Ready && w.owned[GRENADE] {
        w.owned[GRENADE] = false;
        if w.current == Some(GRENADE) {
            (w.current, w.wanted) = (None, None);
            play(w, "idle");
        }
    }
}

fn is(body: Option<angine_engine::core::pool::Handle<angine_engine::physics::Body>>, object: ObjectId) -> bool {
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
    let socket = w.content.hands.skeleton.socket("hand_r").expect("checked by Content::load");
    w.palette.socket_world(w.hands_matrix(eye), socket)
}

/// Wants the next owned item up (`turn` 1) or down (-1) the slots, around the ends. Draw and holster follow
/// as with a slot key.
fn next_item(w: &mut World, turn: i32) {
    let count = ITEMS.len() as i32;
    let from = w.wanted.map_or(if turn > 0 { count - 1 } else { 0 }, |i| i as i32);
    let found = (1..=count).map(|k| (from + turn * k).rem_euclid(count) as usize).find(|&i| w.owned[i]);
    if found.is_some() {
        w.wanted = found;
    }
}

fn drop_item(w: &mut World) {
    let Some(i) = w.current.filter(|&i| w.owned[i]) else { return };
    let ahead = w.view() * Vec3::NEG_Z;
    let mut desc = w.items[i].desc.clone();
    // Pointing down, even a sword fits inside the player's own capsule. From there the whole item moves
    // out and stops short of the first thing in the way.
    let turn = Quat::from_rotation_y(w.yaw) * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let from = w.eye() - Vec3::Y * 0.2;
    let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
    let me = Filter { layers: Layers::ALL, exclude: Some(Bodies::object(w.player.body())) };
    let hit = scene.sweep(&w.item_shapes[i], Pose::new(from, turn), ahead, 0.7, me);
    let reach = hit.map_or(0.7, |h| (h.distance - 0.02).max(0.0));
    desc.pose = Pose::new(from + ahead * reach, turn);
    desc.velocity = ahead * 2.0;
    desc.fast = true;
    w.items[i].body = w.bodies.spawn(&desc);
    if w.items[i].body.is_some() {
        w.owned[i] = false;
        (w.current, w.wanted) = (None, None);
        if let Some(a) = w.content.hands.character.action("idle") {
            w.hands.play(a);
        }
    }
}

/// What the player looks at and can use.
fn focus(w: &World) -> Option<(Thing, f32)> {
    let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
    let me = Filter { layers: Layers::ALL, exclude: Some(Bodies::object(w.player.body())) };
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
        let key = ["slot1", "slot2", "slot3"].iter().position(|n| pressed(w, n));
        let focused = (w.choices > 0 && pressed(w, "use")).then_some(w.choice_focus);
        let choose = key.or(focused).filter(|&i| i < w.choices);
        let input = Input { player: w.player.position.to_array(), look, use_held: held(w, "use"), choose, skip: false };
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
    }
}

struct AnimSystem;
impl System<World> for AnimSystem {
    const SPEC: SystemSpec =
        SystemSpec { name: "anim", budget_us: 300, rate: Rate::EveryStep, capacity: 64, when_full: WhenFull::Reject };
    fn run(&mut self, w: &mut World, _: StepContext) {
        while let Some(e) = w.npcs.events.drain().next() {
            if let NpcEvent::Died { npc } = e {
                let actor = &mut w.actors[usize::from(npc)];
                actor.dead = true;
                if let Some(a) = w.content.person.character.action("death") {
                    actor.player.play(a);
                    actor.player.set_speed(1.0);
                }
            }
        }
        // Hand markers are read by the weapons in the next step; people's markers are not used.
        w.hands.step(Update::Full, &mut w.anim_events);
        w.hands.render(1.0, &mut w.palette);
        let bones = (w.content.person.skeleton.bone("neck"), w.content.person.skeleton.bone("head"));
        for (i, actor) in w.actors.iter_mut().enumerate() {
            if !actor.dead {
                let anim = w.npcs.anim(i);
                if anim.action != actor.action {
                    actor.action = anim.action;
                    let name = w.npcs.action_name(i, anim.action);
                    if let Some(a) = w.content.person.character.action(name) {
                        actor.player.play(a);
                    }
                }
                actor.player.set_speed(f64::from(anim.rate));
                actor.player.look = match bones {
                    (Some(neck), Some(head)) => Some(LookAt {
                        neck,
                        head,
                        // Character space: undo the body's yaw.
                        direction: anim.look.map_or(Vec3::ZERO, |d| Quat::from_rotation_y(-anim.yaw) * d),
                        yaw_limit: 1.2,
                        pitch_limit: 0.6,
                        response: 8.0,
                    }),
                    _ => None,
                };
            }
            actor.player.step(Update::Full, &mut w.people_events);
            let at = w.npcs.position(i);
            // Markers of a clip blended out after a stop are still steps; a corpse makes none.
            let feet = w.people_events.drain().filter(|e| EVENTS.get(e.event) == Some(&"foot")).count();
            if feet > 0 && !actor.dead && w.sounds.len() < crate::world::SOUND_QUEUE {
                w.sounds.push((STEP, at));
            }
        }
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
