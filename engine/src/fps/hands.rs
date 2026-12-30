//! What the player holds. The state stays in the game's fields (so its saves choose what to keep);
//! these are the rules.

use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use super::walk::Pad;
use crate::anim::{AnimEvent, Character, Palette, Player, Skeleton};
use crate::combat::{Charge, ClipName, Explosives, Item, Marker, Markers, SoundName, Weapon, WeaponState};
use crate::core::event::EventQueue;
use crate::core::pool::Handle;
use crate::physics::{Bodies, Body, BodyDesc, Filter, Layers, ObjectId, Pose, Scene, Shape, StaticWorld, SurfaceId};

/// The input action of each slot, as far as there are keys for them.
pub const SLOTS: [&str; 9] = ["slot1", "slot2", "slot3", "slot4", "slot5", "slot6", "slot7", "slot8", "slot9"];

/// The slot whose key (by action name, in slot order) was pressed. There need not be a key for each.
pub fn slot_key(pad: Pad, keys: &[&str]) -> Option<usize> {
    keys.iter().position(|n| pad.map.action(n).is_some_and(|a| pad.input.pressed(a)))
}

/// Wheel notches of this step, from the actions `next_item` and `previous_item`.
pub fn wheel(pad: Pad) -> i32 {
    i32::from(pad.pressed("next_item")) - i32::from(pad.pressed("previous_item"))
}

/// The next owned item up (`turn` 1) or down (-1) the slots, around the ends.
pub fn next_owned(owned: &[bool], wanted: Option<usize>, turn: i32) -> Option<usize> {
    let count = owned.len() as i32;
    let from = wanted.map_or(if turn > 0 { count - 1 } else { 0 }, |i| i as i32);
    (1..=count).map(|k| (from + turn * k).rem_euclid(count) as usize).find(|&i| owned[i])
}

/// A new item is drawn once the old one is away, and one taken back once its cut-off use is over.
pub fn switch(current: &mut Option<usize>, wanted: Option<usize>, weapons: &[Weapon]) {
    let away = |i: Option<usize>| i.is_none_or(|i| weapons[i].state() == WeaponState::Holstered);
    if wanted != *current && away(*current) && away(wanted) {
        *current = wanted;
    }
}

/// The weapon markers in the hands' events of the last step, and whether one of them is `release`.
pub fn markers(events: &mut EventQueue<AnimEvent>, names: &[&str]) -> (Markers, bool) {
    let (mut markers, mut release) = (Markers::NONE, false);
    for e in events.drain() {
        release |= names.get(e.event) == Some(&"release");
        if let Some(m) = names.get(e.event).and_then(|n| Marker::from_name(n)) {
            markers.insert(m);
        }
    }
    (markers, release)
}

pub fn play(hands: &mut Player, character: &Character, action: &str) {
    if let Some(a) = character.action(action) {
        hands.play(a);
    }
}

/// Plays the hands' clip of the state a weapon entered; returns the sound that goes with it.
pub fn enter(hands: &mut Player, character: &Character, item: &Item, state: WeaponState) -> Option<u16> {
    let (clip, sound) = match state {
        WeaponState::Drawing => (Some(ClipName::Draw), Some(SoundName::Draw)),
        WeaponState::Idle => (Some(ClipName::Idle), None),
        WeaponState::Using => (Some(ClipName::Use), Some(SoundName::Use)),
        WeaponState::Reloading => (Some(ClipName::Reload), Some(SoundName::Reload)),
        WeaponState::Holstering => (Some(ClipName::Holster), Some(SoundName::Holster)),
        WeaponState::Holstered => (None, None),
    };
    // No draw or holster clip: blend to the item's idle, or to empty hands.
    let clip = clip.and_then(|c| match c {
        ClipName::Draw => item.clip(c).or_else(|| item.clip(ClipName::Idle)),
        _ => item.clip(c),
    });
    let action = match clip {
        Some(a) => character.actions().get(usize::from(a)),
        None => character.action("idle"),
    };
    if let Some(a) = action {
        hands.play(a);
    }
    sound.and_then(|s| item.sound(s))
}

/// The hands' model matrix: `offset` moves them in view space from where the model has them.
pub fn matrix(eye: Vec3, view: Quat, offset: Vec3, armature: Mat4) -> Mat4 {
    Mat4::from_rotation_translation(view, eye + view * offset) * armature
}

/// World matrix of the socket `hand_r`; the identity for a model without it.
pub fn socket(skeleton: &Skeleton, palette: &Palette, hands: Mat4) -> Mat4 {
    skeleton.socket("hand_r").map_or(Mat4::IDENTITY, |s| palette.socket_world(hands, s))
}

/// How far a shape (or a ball) gets from `from` along `dir`, short of the first thing in the way.
/// `exclude` is the player's own body.
pub fn reach(
    statics: &StaticWorld,
    bodies: &Bodies,
    exclude: ObjectId,
    shape: &Shape,
    from: Pose,
    dir: Vec3,
    max: f32,
) -> f32 {
    let scene = Scene { world: statics, moving: bodies.colliders() };
    let me = Filter { layers: Layers::ALL, exclude: Some(exclude) };
    scene.sweep(shape, from, dir, max, me).map_or(max, |h| (h.distance - 0.02).max(0.0))
}

/// Keeps a carried body ahead of the eye. Call before the bodies step.
pub fn carry(bodies: &mut Bodies, body: Handle<Body>, eye: Vec3, yaw: f32, pitch: f32) {
    // Never into the floor or behind the head, however far the player looks down or up.
    let look = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch.clamp(-0.4, 0.6));
    let hold = eye + look * Vec3::new(0.0, -0.25, -1.3);
    if let Some(b) = bodies.get(body) {
        let velocity = ((hold - b.center()) * 12.0).clamp_length_max(8.0);
        bodies.set_velocity(body, velocity, Vec3::ZERO);
    }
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

/// Hold `fire` to draw back, let go to throw. The hands need the clips named here, the throw one with a
/// `release` event.
pub struct Throw<'a> {
    /// Explosive kind.
    pub kind: u16,
    /// Metres per second along the view, and the lift on top.
    pub speed: f32,
    pub loft: f32,
    /// Steps from the release to the next one: the rest of the clip.
    pub recover: u8,
    /// What it is made of, for its bounce.
    pub surface: SurfaceId,
    pub hold_clip: &'a str,
    pub throw_clip: &'a str,
    pub idle_clip: &'a str,
}

/// What a throw acts on.
pub struct ThrowParts<'a> {
    pub statics: &'a StaticWorld,
    pub explosives: &'a mut Explosives,
    pub bodies: &'a mut Bodies,
    pub hands: &'a mut Player,
    pub character: &'a Character,
    /// The player's body.
    pub owner: ObjectId,
    pub eye: Vec3,
    pub yaw: f32,
    pub view: Quat,
    /// The body of one in flight.
    pub body: &'a BodyDesc,
}

impl ThrowParts<'_> {
    /// Ahead of the eye by the yaw alone, outside the player's capsule wherever the view points, and short
    /// of a wall.
    fn from(&self) -> Vec3 {
        let ahead = Quat::from_rotation_y(self.yaw) * Vec3::NEG_Z;
        let from = self.eye - Vec3::Y * 0.1;
        let Ok(ball) = Shape::sphere(0.06) else { return from };
        from + ahead * reach(self.statics, self.bodies, self.owner, &ball, Pose::at(from), ahead, 0.45)
    }
}

/// This step's keys of a throw.
#[derive(Clone, Copy)]
pub struct ThrowKeys {
    /// The thrown item is out and stays out.
    pub in_hand: bool,
    /// Its weapon is idle.
    pub ready: bool,
    pub pressed: bool,
    pub held: bool,
    /// The `release` marker came.
    pub release: bool,
}

impl Throw<'_> {
    /// One step. `stock` falls by one with each throw. The caller takes the empty slot away.
    pub fn step(&self, state: Toss, keys: ThrowKeys, stock: &mut u8, p: ThrowParts) -> Toss {
        let next = match state {
            Toss::Ready if keys.in_hand && keys.ready && *stock > 0 && keys.pressed => {
                let from = p.from();
                match p.explosives.hold(self.kind, p.owner, from) {
                    Some(charge) => {
                        play(p.hands, p.character, self.hold_clip);
                        Toss::Drawn(charge)
                    }
                    None => Toss::Ready,
                }
            }
            // Put away before it left the hand: the pin is still in.
            Toss::Drawn(charge) | Toss::Swinging(charge) if !keys.in_hand => {
                p.explosives.remove(charge, p.bodies);
                Toss::Ready
            }
            Toss::Drawn(charge) if !keys.held => {
                play(p.hands, p.character, self.throw_clip);
                Toss::Swinging(charge)
            }
            Toss::Swinging(charge) if keys.release => {
                let mut desc = p.body.clone();
                desc.pose = Pose::new(p.from(), p.view);
                desc.velocity = p.view * Vec3::NEG_Z * self.speed + Vec3::Y * self.loft;
                desc.spin = p.view * Vec3::X * -8.0;
                desc.spin_damping = 0.6;
                desc.surface = self.surface;
                if p.explosives.throw(charge, p.bodies, &desc) {
                    *stock -= 1;
                    Toss::Recover(self.recover)
                } else {
                    // No free body: it stays.
                    p.explosives.remove(charge, p.bodies);
                    play(p.hands, p.character, self.idle_clip);
                    Toss::Ready
                }
            }
            Toss::Recover(_) if !keys.in_hand => Toss::Ready,
            Toss::Recover(0) => {
                play(p.hands, p.character, self.idle_clip);
                Toss::Ready
            }
            Toss::Recover(n) => Toss::Recover(n - 1),
            other => other,
        };
        if let Toss::Drawn(charge) | Toss::Swinging(charge) = next {
            let from = p.from();
            p.explosives.carry(charge, from);
        }
        next
    }
}
