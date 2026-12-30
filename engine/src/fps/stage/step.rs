//! One fixed step of a stage, as scheduler systems in the order they run.

use glam::{Quat, Vec3};

use super::content::{BLAST, Content, EVENTS};
use super::{Happened, PropKind, STRIKABLE, Stage, THROWN, Thing};
use crate::anim::Update;
use crate::combat::{ActionDef, BlastScene, Damage, SoundName, WeaponInput, WeaponState};
use crate::core::pool::Handle;
use crate::core::system::{Rate, Scheduler, StepContext, System, SystemSpec};
use crate::fps::hands::{self, SLOTS, ThrowKeys, ThrowParts};
use crate::fps::level::drive_door;
use crate::fps::{Pad, Throw, Toss, people};
use crate::npc::{NpcInput, Target};
use crate::physics::{Bodies, Body, Filter, Layers, ObjectId, Pose, Scene, Shape};
use crate::render::Camera;
use crate::story::{Input, Space, StoryEvent};

/// The keys that answer a dialogue; it shows three choices at a time.
const CHOICES: usize = 3;
/// How far a shot and a blast are heard, metres.
const HEARD: [f32; 2] = [20.0, 40.0];

/// The step's input; `content` is a clone of the stage's, so that the stage stays free to change.
fn pad<'a>(content: &'a Content, w: &Stage) -> Pad<'a> {
    Pad { map: &content.map, input: w.input }
}

/// `pad` for what moves and acts: nothing is held while the story has taken control.
fn free_pad<'a>(content: &'a Content, w: &Stage) -> Pad<'a> {
    let input = if w.story.control_locked() { Default::default() } else { w.input };
    Pad { map: &content.map, input }
}

/// The camera particles are culled, sorted and faded by. A fixed 16:9, so the simulation does not depend on
/// the window.
pub(super) fn camera(eye: Vec3, view: Quat) -> Camera {
    Camera::perspective(eye, eye + view * Vec3::NEG_Z, view * Vec3::Y, 1.2, 16.0 / 9.0, 0.05, 200.0)
}

fn me(w: &Stage) -> ObjectId {
    Bodies::object(w.walker.player.body())
}

fn is(body: Option<Handle<Body>>, object: ObjectId) -> bool {
    body.is_some_and(|h| Bodies::object(h) == object)
}

fn cue(w: &mut Stage, sound: Option<u16>, at: Vec3) {
    if let Some(sound) = sound {
        w.sounds.push(sound, at);
    }
}

fn burst(w: &mut Stage, effect: Option<u16>, at: Vec3, seed: u64) {
    if let Some(effect) = effect {
        let _ = w.particles.start(w.content.effects.get(effect), at, seed);
    }
}

impl Stage {
    /// One 60 Hz step. What happened is in `happened` afterwards.
    pub fn step(&mut self, input: crate::core::input::StepInput) {
        self.input = input;
        self.happened.clear();
        self.npcs.events.clear();
        let mut scheduler = self.scheduler.take().expect("back after every step");
        scheduler.step(self);
        self.scheduler = Some(scheduler);
        self.steps += 1;
    }

    /// An event of the story from the game: its triggers, the explosives and breakables that wait for it.
    pub fn raise(&mut self, event: u16) {
        self.story.raise(event);
        self.heard(event);
    }

    fn heard(&mut self, event: u16) {
        self.explosives.event(event);
        self.fractures.break_event(&mut self.bodies, self.story.name(Space::Event, event));
        self.happened.push(Happened::Event(event));
    }
}

struct PhysicsSystem;
impl System<Stage> for PhysicsSystem {
    const SPEC: SystemSpec = SystemSpec { name: "physics", budget_us: 3000, rate: Rate::EveryStep };
    fn run(&mut self, w: &mut Stage, _: StepContext) {
        let content = w.content.clone();
        let pad = free_pad(&content, w);
        w.walker.look(pad);
        if let Some(h) = w.carried.and_then(|i| w.props[i].prop.body) {
            hands::carry(&mut w.bodies, h, w.walker.eye(), w.walker.yaw, w.walker.pitch);
        }
        for p in &w.props {
            if let Some(hinge) = p.hinge {
                drive_door(&mut w.bodies, hinge, p.open);
            }
        }
        w.bodies.step(&w.statics, &mut w.impacts);

        if w.walker.walk(pad, &w.statics, &mut w.bodies) {
            cue(w, content.own.step, w.walker.player.position);
        }

        people::remember(&mut w.actors, &w.npcs);
        let view = NpcInput { player: w.walker.player.position, view: w.eye(), view_dir: w.view() * Vec3::NEG_Z };
        w.npcs.step(&w.statics, &mut w.bodies, &view);
        w.health.tick();
        strikes(w);
    }
}

/// The attacks of NPCs: they hit what they are meant for unless something stands between.
fn strikes(w: &mut Stage) {
    for i in 0..w.npcs.len() {
        let (Some((target, amount)), Some(from)) = (w.npcs.strike(i), w.npcs.body(i)) else { continue };
        let (body, to) = match target {
            Target::Player => (Some(w.walker.player.body()), w.walker.player.position),
            Target::Npc(n) => (w.npcs.body(n), w.npcs.position(n)),
        };
        let Some(body) = body else { continue };
        let chest = |feet: Vec3| feet + Vec3::Y * 1.1;
        let (from, to, source) = (chest(w.npcs.position(i)), chest(to), Bodies::object(from));
        let direction = (to - from).try_normalize().unwrap_or(Vec3::Y);
        let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
        let filter = Filter { layers: STRIKABLE, exclude: Some(source) };
        let hit = scene.raycast(from, direction, from.distance(to), filter);
        if hit.is_none_or(|h| is(Some(body), h.object)) {
            // A kind of `KINDS`: blade.
            let target = Bodies::object(body);
            w.damage.push(Damage { source, target, amount, point: to, direction, impulse: 0.0, kind: 1 });
        }
    }
}

struct CombatSystem;
impl System<Stage> for CombatSystem {
    const SPEC: SystemSpec = SystemSpec { name: "combat", budget_us: 1000, rate: Rate::EveryStep };
    fn run(&mut self, w: &mut Stage, _: StepContext) {
        weapons(w);
        damage(w);
    }
}

fn weapons(w: &mut Stage) {
    // A handle of its own: the items stay borrowed while the stage changes.
    let content = w.content.clone();
    let pad = free_pad(&content, w);
    // Slot keys answer a dialogue while one offers choices.
    let slot = hands::slot_key(pad, &SLOTS[..w.owned.len()]);
    if let Some(i) = slot.filter(|&i| w.choices == 0 && w.owned[i]) {
        w.wanted = Some(i);
    }
    // The wheel walks the choices of a dialogue, else the items carried.
    if w.choices > 0 {
        let turn = hands::wheel(self::pad(&content, w));
        w.choice_focus = (w.choice_focus as i32 + turn).rem_euclid(w.choices as i32) as usize;
    } else if let turn @ (-1 | 1) = hands::wheel(pad)
        && let Some(i) = hands::next_owned(&w.owned, w.wanted, turn)
    {
        w.wanted = Some(i);
    }
    if pad.pressed("drop") {
        drop_item(w);
    }
    let (markers, release) = hands::markers(&mut w.anim_events, &EVENTS);
    hands::switch(&mut w.current, w.wanted, &w.weapons);
    let armed = w.carried.is_none();
    for (i, slot) in content.slots.iter().enumerate() {
        let item = content.item(i);
        let mine = w.current == Some(i);
        let keep = mine && w.wanted == Some(i);
        // The use of a thrown item is `toss`, not the weapon's.
        let usable = keep && armed && slot.thrown.is_none();
        let input = WeaponInput {
            draw: keep && w.weapons[i].state() == WeaponState::Holstered,
            holster: !keep && w.weapons[i].state() != WeaponState::Holstered,
            use_pressed: usable && pad.pressed("fire"),
            use_held: usable && pad.held("fire"),
            reload: keep && pad.pressed("reload"),
            markers: if mine { markers } else { Default::default() },
        };
        let out = w.weapons[i].step(item, input);
        let eye = w.eye();
        if let (Some(state), Some(player), Some(rig)) = (out.entered.filter(|_| mine), &mut w.hands, &content.hands) {
            let sound = hands::enter(player, &rig.character, item, state);
            cue(w, sound, eye);
        }
        if out.dry {
            cue(w, item.sound(SoundName::Dry), eye);
        }
        if out.fire {
            let kick = w.weapons[i].recoil();
            let aim =
                Quat::from_rotation_y(w.walker.yaw + kick.yaw) * Quat::from_rotation_x(w.walker.pitch + kick.pitch);
            let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
            w.ballistics.fire(scene, item, eye, aim * Vec3::NEG_Z, me(w), &mut w.damage);
            w.npcs.noise(0, eye, HEARD[0]);
            if let Some(muzzle) = content.own.muzzle {
                let _ = w.flash.start(content.effects.get(muzzle), content.def.muzzle.into(), w.steps);
            }
        }
        if let (Some(n), Some(rig)) = (slot.melee, &content.hands) {
            // World matrix of the right hand's socket, as of the last step's pose.
            let hand = hands::socket(&rig.skeleton, &w.palette, w.hands_matrix(eye));
            let (swing, sweep, me) = (mine && out.swing_started, mine && out.swinging, me(w));
            let blade = w.melee[n].blade(hand);
            let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
            w.melee[n].step(scene, blade, swing, sweep, me, &mut w.damage);
        }
        match item.action {
            ActionDef::Consume { amount, .. } if out.consumed => w.health.heal(amount),
            ActionDef::Event(event) if out.used => w.raise(event),
            _ => {}
        }
    }
    toss(w, release);
}

fn damage(w: &mut Stage) {
    let content = w.content.clone();
    let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
    w.ballistics.step(scene, &mut w.damage);
    blasts(w);
    while let Some(d) = w.damage.drain().next() {
        // A blast has its own sound and dust, and sets off other charges itself.
        let part = w.bodies.handle(d.target).and_then(|h| w.fractures.part(h));
        if d.kind != BLAST {
            if part.is_none() {
                cue(w, content.own.hit, d.point);
                burst(w, content.own.spark, d.point, w.steps ^ 1);
            }
            w.explosives.damage(&w.bodies, &d);
        }
        if d.target == me(w) {
            if w.health.apply(&d, &mut w.deaths) != crate::combat::Outcome::Ignored {
                cue(w, content.own.hurt, w.eye());
                if w.health.is_dead() {
                    w.happened.push(Happened::Died);
                }
            }
            continue;
        }
        if w.npcs.npc_of(d.target).is_some() {
            w.npcs.damage(&d, &mut w.bodies);
            continue;
        }
        if let Some(i) = w.props.iter().position(|p| is(p.prop.body, d.target)) {
            w.happened.push(Happened::Hit(i, d));
        }
        if w.fractures.damage(&mut w.bodies, &d, 0.35) {
            continue;
        }
        // Hit but not broken: it sounds and dusts like what it is made of.
        if d.kind != BLAST
            && let Some((effect, sound)) = part.and_then(|(material, _)| content.materials[material as usize])
        {
            cue(w, Some(sound), d.point);
            burst(w, Some(effect), d.point, w.steps ^ 1);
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
        if e.effect == crate::fracture::Effect::Break
            && let Some((effect, sound)) = content.materials[e.material as usize]
        {
            cue(w, Some(sound), e.point);
            burst(w, Some(effect), e.point, w.steps ^ 2);
        }
    }
}

/// Impacts and blasts, before the damage queue is drained and before `fractures.step`.
fn blasts(w: &mut Stage) {
    for hit in w.impacts.pending_events() {
        w.explosives.impact(&w.bodies, hit);
    }
    let player = me(w);
    let push = w.explosives.step(BlastScene {
        world: &w.statics,
        bodies: &mut w.bodies,
        fractures: &mut w.fractures,
        damage: &mut w.damage,
        player,
    });
    w.walker.player.knock(push);
    let now = w.steps;
    w.booms.expire(now);
    let (smoke, dust) = (w.content.own.smoke, w.content.own.blast_dust);
    for n in 0..w.explosives.blasts().len() {
        let b = w.explosives.blasts()[n];
        w.booms.add(&b, now);
        cue(w, Some(b.sound), b.position);
        w.npcs.noise(0, b.position, HEARD[1]);
        for (k, effect) in [Some(b.effect), smoke, dust].into_iter().enumerate() {
            let seed = now ^ ((n * 3 + k) as u64) << 8;
            burst(w, effect, b.position, seed);
        }
    }
    // One that went off in the hands.
    let gone = |h| w.bodies.get(h).is_none();
    if w.carried.is_some_and(|i| w.props[i].prop.body.is_none_or(gone)) {
        w.carried = None;
    }
}

fn toss(w: &mut Stage, release: bool) {
    let content = w.content.clone();
    let thrown = |i: usize| content.slots[i].thrown.map(|t| (i, t));
    // The one in hand; any other, to put away what was drawn back.
    let Some((slot, item)) = w.current.and_then(thrown).or_else(|| (0..content.slots.len()).find_map(thrown)) else {
        return;
    };
    let (Some(rig), Some(player)) = (&content.hands, &mut w.hands) else { return };
    let pad = Pad { map: &content.map, input: if w.story.control_locked() { Default::default() } else { w.input } };
    let keys = ThrowKeys {
        in_hand: w.current == Some(slot) && w.wanted == Some(slot) && w.carried.is_none(),
        ready: w.weapons[slot].state() == WeaponState::Idle,
        pressed: pad.pressed("fire"),
        held: pad.held("fire"),
        release,
    };
    let (def, [hold_clip, throw_clip, idle_clip]) = (content.def.throw, &content.slots[slot].clips);
    let throw = Throw {
        kind: item.kind,
        speed: def.speed,
        loft: def.loft,
        recover: def.recover,
        surface: THROWN,
        hold_clip,
        throw_clip,
        idle_clip,
    };
    let parts = ThrowParts {
        statics: &w.statics,
        explosives: &mut w.explosives,
        bodies: &mut w.bodies,
        hands: player,
        character: &rig.character,
        owner: Bodies::object(w.walker.player.body()),
        eye: w.walker.eye(),
        yaw: w.walker.yaw,
        view: w.walker.view(),
        body: &w.items[slot].desc,
    };
    w.toss = throw.step(w.toss, keys, &mut w.stock[item.stock], parts);
    // The last one is gone: an empty hand.
    if w.stock[item.stock] == 0 && w.toss == Toss::Ready && w.owned[slot] {
        w.owned[slot] = false;
        if w.current == Some(slot) {
            empty_hands(w);
        }
    }
}

fn empty_hands(w: &mut Stage) {
    (w.current, w.wanted) = (None, None);
    if let (Some(player), Some(rig)) = (&mut w.hands, &w.content.hands) {
        hands::play(player, &rig.character, "idle");
    }
}

fn drop_item(w: &mut Stage) {
    let Some(i) = w.current.filter(|&i| w.owned[i]) else { return };
    let ahead = w.view() * Vec3::NEG_Z;
    let mut desc = w.items[i].desc.clone();
    // Pointing down, even a sword fits inside the player's own capsule. From there the whole item moves
    // out and stops short of the first thing in the way.
    let turn = Quat::from_rotation_y(w.walker.yaw) * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let from = w.eye() - Vec3::Y * 0.2;
    let reach = hands::reach(&w.statics, &w.bodies, me(w), &w.item_shapes[i], Pose::new(from, turn), ahead, 0.7);
    desc.pose = Pose::new(from + ahead * reach, turn);
    desc.velocity = ahead * 2.0;
    desc.fast = true;
    w.items[i].body = w.bodies.spawn(&desc);
    if w.items[i].body.is_some() {
        w.owned[i] = false;
        empty_hands(w);
    }
}

/// What the player looks at in reach, and how far it is.
fn focus(w: &Stage) -> Option<(Thing, f32)> {
    let scene = Scene { world: &w.statics, moving: w.bodies.colliders() };
    let filter = Filter { layers: Layers::ALL, exclude: Some(me(w)) };
    let ball = Shape::sphere(0.08).expect("a positive radius");
    let hit = scene.sweep(&ball, Pose::at(w.eye()), w.view() * Vec3::NEG_Z, w.content.def.reach, filter)?;
    let prop = || w.props.iter().position(|p| is(p.prop.body, hit.object)).map(Thing::Prop);
    let item = || w.items.iter().position(|p| is(p.body, hit.object)).map(Thing::Item);
    let thing = prop().or_else(item).or_else(|| w.npcs.npc_of(hit.object).map(Thing::Npc))?;
    Some((thing, hit.distance))
}

struct StorySystem;
impl System<Stage> for StorySystem {
    const SPEC: SystemSpec = SystemSpec { name: "story", budget_us: 500, rate: Rate::EveryStep };
    fn run(&mut self, w: &mut Stage, _: StepContext) {
        let content = w.content.clone();
        let pad = pad(&content, w);
        let seen = if w.carried.is_some() { None } else { focus(w) };
        let look = match w.carried {
            Some(_) => w.put_down.map(|id| (id, 0.5)),
            None => seen.and_then(|(thing, distance)| Some((interactable(w, thing)?, distance))),
        };
        let key = hands::slot_key(pad, &SLOTS[..CHOICES]);
        let focused = (w.choices > 0 && pad.pressed("use")).then_some(w.choice_focus);
        let choose = key.or(focused).filter(|&i| i < w.choices);
        let (use_held, skip) = (pad.held("use"), content.map.action("skip").is_some_and(|a| w.input.pressed(a)));
        let input = Input { player: w.walker.player.position, look, use_held, choose, skip };
        w.npcs.report(&mut w.story);
        w.story.step(&input);
        w.story_events.clear();
        w.story_events.extend(w.story.events.drain());
        for n in 0..w.story_events.len() {
            let event = w.story_events[n];
            w.npcs.handle(&event);
            told(w, event, seen.map(|s| s.0));
        }
        let count = w.story.choices().len();
        if count != w.choices || choose.is_some() {
            w.choice_focus = 0;
        }
        w.choices = count;
        w.notice.1 = w.notice.1.saturating_sub(1);
        let (now, to, by) = w.fade;
        w.fade.0 = now + (to - now).clamp(-by, by);
    }
}

fn interactable(w: &Stage, thing: Thing) -> Option<u16> {
    match thing {
        Thing::Prop(i) => w.props[i].interactable,
        Thing::Item(i) => w.item_interactables[i],
        Thing::Npc(i) => w.npc_interactables[i],
    }
}

fn told(w: &mut Stage, event: StoryEvent, seen: Option<Thing>) {
    match event {
        StoryEvent::Prompt { line, disabled, .. } => w.prompt = Some((line, disabled)),
        StoryEvent::PromptHidden => w.prompt = None,
        StoryEvent::Checkpoint(_) => w.checkpoint = true,
        StoryEvent::Interacted(id) => interact(w, id, seen),
        StoryEvent::Game(event) => w.heard(event),
        // Skipped, or another line came first. At its own end it is silent already.
        StoryEvent::SubtitleHide => w.hush = true,
        StoryEvent::Voice(id) => w.voice = w.content.story_sounds.get(usize::from(id)).copied(),
        StoryEvent::Sound(id) => cue(w, w.content.story_sounds.get(usize::from(id)).copied(), w.eye()),
        StoryEvent::Camera(id) => {
            // Checked at load.
            let level = &w.content.level;
            let node = crate::fps::level::spawn(level, w.story.name(Space::Camera, id)).map(|s| s.node);
            w.camera = node.ok().map(|n| level.node_world(n));
        }
        StoryEvent::SequenceEnd { .. } => w.camera = None,
        StoryEvent::Fade { out, seconds } => {
            w.fade.1 = f32::from(u8::from(out));
            w.fade.2 = 1.0 / (seconds * 60.0).max(1.0);
        }
        StoryEvent::InspectOpen(line) => w.inspected = Some(line),
        StoryEvent::InspectClose => w.inspected = None,
        StoryEvent::Error(what) => eprintln!("{}", crate::fps::level::fail("story", what, "see the story's files")),
        _ => {}
    }
}

fn interact(w: &mut Stage, id: u16, seen: Option<Thing>) {
    let own = &w.content.own;
    let (door, take) = (own.door, own.take);
    if w.put_down == Some(id) {
        // A thing held perfectly still has fallen asleep, and would hang in the air.
        if let Some(h) = w.carried.take().and_then(|i| w.props[i].prop.body) {
            w.bodies.wake(h);
        }
        w.happened.push(Happened::Interacted(id, None));
        return;
    }
    let seen = seen.filter(|&t| interactable(w, t) == Some(id));
    match seen {
        Some(Thing::Prop(i)) => match w.props[i].kind {
            PropKind::Door(_) => {
                w.props[i].open = !w.props[i].open;
                cue(w, door, w.eye());
            }
            PropKind::Carry => w.carried = Some(i),
            _ => {}
        },
        Some(Thing::Item(i)) if w.items[i].body.is_some() => {
            w.give(i);
            cue(w, take, w.eye());
        }
        _ => {}
    }
    w.happened.push(Happened::Interacted(id, seen));
}

struct EffectsSystem;
impl System<Stage> for EffectsSystem {
    const SPEC: SystemSpec = SystemSpec { name: "effects", budget_us: 1500, rate: Rate::EveryStep };
    fn run(&mut self, w: &mut Stage, _: StepContext) {
        // With the camera, not the eye alone: dust out of view is dropped.
        let camera = camera(w.eye(), w.view());
        w.particles.step(&camera);
        w.flash.step(Vec3::ZERO);
    }
}

struct AnimSystem;
impl System<Stage> for AnimSystem {
    const SPEC: SystemSpec = SystemSpec { name: "anim", budget_us: 300, rate: Rate::EveryStep };
    fn run(&mut self, w: &mut Stage, _: StepContext) {
        // Hand markers are read by the weapons in the next step.
        if let Some(player) = &mut w.hands {
            player.step(Update::Full, &mut w.anim_events);
            player.render(1.0, &mut w.palette);
        }
        let foot = EVENTS.iter().position(|&e| e == "foot");
        let (rigs, step) = (&w.content.people, w.content.own.step);
        people::animate(&mut w.actors, &w.npcs, rigs, &mut w.people_events, foot, step, &mut w.sounds);
    }
}

pub(super) fn scheduler() -> Scheduler<Stage> {
    let mut s = Scheduler::new();
    s.add_system(PhysicsSystem).expect("unique names, valid specs");
    s.add_system(CombatSystem).expect("unique names, valid specs");
    s.add_system(StorySystem).expect("unique names, valid specs");
    s.add_system(EffectsSystem).expect("unique names, valid specs");
    s.add_system(AnimSystem).expect("unique names, valid specs");
    s
}
