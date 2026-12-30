use super::*;
use crate::core::error::{EngineError, SAVED_STATE_INVALID};
use crate::core::event::EventQueue;
use crate::core::pool::refill;
use glam::Vec2;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimEvent {
    pub character: u32,
    pub event: usize,
}

struct Playback {
    action: Action,
    time: i64,
    speed: f64,
    cursor: Cursor,
}

impl Playback {
    fn new(action: &Action) -> Self {
        let time = if action.speed < 0.0 && !action.looping { action.clip.duration } else { 0 };
        Self { action: action.clone(), time, speed: action.speed, cursor: [[0; 3]; MAX_BONES] }
    }
    fn position(&self, t: i64) -> i64 {
        let d = self.action.clip.duration;
        if self.action.looping { t.rem_euclid(d) } else { t.clamp(0, d) }
    }
    fn advance(&mut self, id: u32, queue: Option<&mut EventQueue<AnimEvent>>) {
        let a = &self.action;
        let from = self.time;
        let end = from.saturating_add(ticks(self.speed / 60.0));
        self.time = self.position(end);
        let Some(q) = queue else { return };
        if a.events.is_empty() {
            return;
        }
        let to = if a.looping { end } else { self.time };
        let d = a.clip.duration;
        // Half-open intervals exclude the departure even when direction changes.
        let mut emit = |event| {
            q.push(AnimEvent { character: id, event });
        };
        if from < to {
            let last = if a.looping { to / d } else { 0 };
            for cycle in 0..=last {
                for &(t, event) in &*a.events {
                    let at = (cycle * d).saturating_add(t);
                    if from < at && at <= to {
                        emit(event)
                    }
                }
            }
        } else if from > to {
            let first = if a.looping { to.div_euclid(d) } else { 0 };
            for cycle in (first..=0).rev() {
                for &(t, event) in a.events.iter().rev() {
                    let at = cycle as i128 * d as i128 + t as i128;
                    if to as i128 <= at && at < from as i128 {
                        emit(event)
                    }
                }
            }
        }
    }
    fn sample(&mut self, pose: &mut Pose, mask: u64, weight: f32) {
        self.action.clip.sample((self.time as f64 / HZ as f64) as f32, &mut self.cursor, pose, mask, weight)
    }
}

/// One playing action in a save. Times are clock ticks, `speed` is `f64::to_bits`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PlaybackSave {
    action: Arc<str>,
    time: i64,
    speed: u64,
}

/// Everything `Player` needs to go on bit for bit. `f64` values are stored as bits, because text
/// formats may round them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlayerSave {
    current: PlaybackSave,
    outgoing: Option<PlaybackSave>,
    layer: Option<(PlaybackSave, u64, f32)>,
    fade_elapsed: u64,
    /// Translation, rotation, scale of every bone: frozen, base, previous, pose.
    poses: [Vec<[f32; 10]>; 4],
    rate: u8,
    phase: u8,
    /// (neck, head, direction, yaw limit, pitch limit, response)
    look: Option<(usize, usize, [f32; 3], f32, f32, f32)>,
    angles: [f32; 2],
}

fn pack_pose(old: Vec<[f32; 10]>, pose: &Pose, bones: usize) -> Vec<[f32; 10]> {
    let pack = |t: &Transform| {
        let ([a, b, c], [d, e, f, g], [h, i, j]) = (t.translation.into(), t.rotation.into(), t.scale.into());
        [a, b, c, d, e, f, g, h, i, j]
    };
    refill(old, bones, pose[..bones].iter().map(pack))
}

fn unpack_pose(saved: &[[f32; 10]]) -> Pose {
    let mut pose = [Transform::IDENTITY; MAX_BONES];
    for (t, v) in pose.iter_mut().zip(saved) {
        *t = Transform {
            translation: Vec3::new(v[0], v[1], v[2]),
            rotation: Quat::from_xyzw(v[3], v[4], v[5], v[6]),
            scale: Vec3::new(v[7], v[8], v[9]),
        };
    }
    pose
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Update {
    Full,
    Hold10,
    Interpolate10,
}

#[derive(Clone, Copy)]
pub struct LookAt {
    pub neck: usize,
    pub head: usize,
    /// Direction from the head to the target in character space. Forward is -Z.
    pub direction: Vec3,
    pub yaw_limit: f32,
    pub pitch_limit: f32,
    pub response: f32,
}

pub type SkinMatrix = [[f32; 4]; 3];
pub struct Palette {
    globals: [Mat4; MAX_BONES],
    rows: [SkinMatrix; MAX_BONES],
    count: usize,
}
impl Default for Palette {
    fn default() -> Self {
        Self { globals: [Mat4::IDENTITY; MAX_BONES], rows: [[[0.0; 4]; 3]; MAX_BONES], count: 0 }
    }
}
impl Palette {
    pub fn rows(&self) -> &[SkinMatrix] {
        &self.rows[..self.count]
    }
    pub fn socket_world(&self, world: Mat4, socket: &Socket) -> Mat4 {
        world * self.globals[socket.bone] * socket.offset
    }
}

/// Keeps its own handles to the actions it plays, so it borrows nothing.
pub struct Player {
    id: u32,
    current: Playback,
    outgoing: Option<Playback>,
    layer: Option<(Playback, u64, f32)>,
    fade_elapsed: f64,
    frozen: Pose,
    base: Pose,
    previous: Pose,
    pose: Pose,
    rate: Update,
    phase: u8,
    pub look: Option<LookAt>,
    angles: Vec2,
}
impl Player {
    pub fn new(id: u32, action: &Action) -> Self {
        let mut current = Playback::new(action);
        let mut base = [Transform::IDENTITY; MAX_BONES];
        current.sample(&mut base, u64::MAX, 1.0);
        Self {
            id,
            current,
            outgoing: None,
            layer: None,
            fade_elapsed: f64::INFINITY,
            frozen: base,
            base,
            previous: base,
            pose: base,
            rate: Update::Full,
            phase: 0,
            look: None,
            angles: Vec2::ZERO,
        }
    }
    pub fn play(&mut self, action: &Action) {
        assert!(self.current.action.clip.rig.same(&action.clip.rig));
        let old = std::mem::replace(&mut self.current, Playback::new(action));
        self.frozen = self.base;
        // An interrupted blend starts from its last composite, before layer and look.
        self.outgoing = (self.fade_elapsed >= old.action.fade as f64 && action.fade > 0.0).then_some(old);
        self.fade_elapsed = 0.0;
    }
    pub fn set_speed(&mut self, speed: f64) {
        assert!(speed.is_finite());
        self.current.speed = speed;
    }
    pub fn layer(&mut self, action: Option<&Action>, mask: u64, weight: f32) {
        self.layer = action.map(|a| {
            assert!(a.clip.rig.same(&self.current.action.clip.rig));
            // `max` turns NaN into 0; `clamp` alone keeps it and spoils every bone.
            (Playback::new(a), mask, weight.clamp(0.0, 1.0).max(0.0))
        });
    }
    pub fn seek(&mut self, seconds: f64) {
        self.current.time = self.current.position(ticks(seconds));
        self.outgoing = None;
        self.fade_elapsed = f64::INFINITY;
        self.evaluate(0.0);
        self.previous = self.pose;
        self.phase = 0;
    }
    /// Allocates; not for use inside a frame.
    pub fn save(&self) -> PlayerSave {
        self.save_over(PlayerSave::default())
    }

    /// `save` in the memory of an older one.
    pub(crate) fn save_over(&self, old: PlayerSave) -> PlayerSave {
        let [a, b, c, d] = old.poses;
        let play =
            |p: &Playback| PlaybackSave { action: p.action.shared_name(), time: p.time, speed: p.speed.to_bits() };
        let bones = self.current.action.clip.rig.bones.len();
        PlayerSave {
            current: play(&self.current),
            outgoing: self.outgoing.as_ref().map(play),
            layer: self.layer.as_ref().map(|(p, mask, weight)| (play(p), *mask, *weight)),
            fade_elapsed: self.fade_elapsed.to_bits(),
            poses: [(a, &self.frozen), (b, &self.base), (c, &self.previous), (d, &self.pose)]
                .map(|(old, p)| pack_pose(old, p, bones)),
            rate: match self.rate {
                Update::Full => 0,
                Update::Hold10 => 1,
                Update::Interpolate10 => 2,
            },
            phase: self.phase,
            look: self.look.map(|l| (l.neck, l.head, l.direction.into(), l.yaw_limit, l.pitch_limit, l.response)),
            angles: self.angles.into(),
        }
    }

    /// Takes over a saved state. `character` holds the actions, on the skeleton this player plays.
    /// A save is untrusted: every field is checked first and a bad one changes nothing (E1302).
    pub fn restore(&mut self, save: &PlayerSave, character: &Character) -> Result<(), EngineError> {
        let rig = self.current.action.clip.rig.clone();
        let bones = rig.bones.len();
        let mut bad = Vec::new();
        let mut play = |field: &'static str, s: &PlaybackSave| {
            let action = character.action(&s.action).filter(|a| a.clip.rig.same(&rig));
            let speed = f64::from_bits(s.speed);
            match action.filter(|a| (0..=a.clip.duration).contains(&s.time) && speed.is_finite()) {
                Some(a) => Some(Playback { time: s.time, speed, ..Playback::new(a) }),
                None => {
                    bad.push(field);
                    None
                }
            }
        };
        let current = play("current", &save.current);
        let outgoing = save.outgoing.as_ref().and_then(|s| play("outgoing", s));
        let layer = save.layer.as_ref().and_then(|(s, mask, weight)| Some((play("layer", s)?, *mask, *weight)));
        let fade_elapsed = f64::from_bits(save.fade_elapsed);
        let poses_ok = save.poses.iter().all(|p| p.len() == bones && p.as_flattened().iter().all(|v| v.is_finite()));
        let look_ok = save.look.is_none_or(|(neck, head, direction, yaw, pitch, response)| {
            neck < bones && head < bones && [yaw, pitch, response].iter().chain(&direction).all(|v| v.is_finite())
        });
        for (ok, field) in [
            (save.layer.as_ref().is_none_or(|l| (0.0..=1.0).contains(&l.2)), "layer weight"),
            (fade_elapsed >= 0.0, "fade_elapsed"),
            (poses_ok, "poses"),
            (save.rate < 3, "rate"),
            (save.phase < 6, "phase"),
            (look_ok, "look"),
            (save.angles.iter().all(|v| v.is_finite()), "angles"),
        ] {
            if !ok {
                bad.push(field);
            }
        }
        let Some(current) = current.filter(|_| bad.is_empty()) else {
            return Err(EngineError::new(SAVED_STATE_INVALID, "Player", bad.join(", "), "a save of this character"));
        };
        let [frozen, base, previous, pose] = [0, 1, 2, 3].map(|i| unpack_pose(&save.poses[i]));
        (self.current, self.outgoing, self.layer, self.fade_elapsed) = (current, outgoing, layer, fade_elapsed);
        (self.frozen, self.base, self.previous, self.pose) = (frozen, base, previous, pose);
        self.rate = [Update::Full, Update::Hold10, Update::Interpolate10][usize::from(save.rate)];
        self.phase = save.phase;
        self.look = save.look.map(|(neck, head, direction, yaw_limit, pitch_limit, response)| LookAt {
            neck,
            head,
            direction: direction.into(),
            yaw_limit,
            pitch_limit,
            response,
        });
        self.angles = save.angles.into();
        Ok(())
    }

    pub fn step(&mut self, rate: Update, events: &mut EventQueue<AnimEvent>) {
        self.current.advance(self.id, Some(events));
        if let Some(old) = &mut self.outgoing {
            old.advance(self.id, None)
        }
        if let Some((layer, _, weight)) = &mut self.layer {
            layer.advance(self.id, (*weight > 0.0).then_some(events))
        }
        self.fade_elapsed += 1.0 / 60.0;
        if self.rate != rate {
            self.phase = 0;
            self.rate = rate
        }
        self.phase += 1;
        if rate != Update::Full && self.phase < 6 {
            return;
        }
        self.previous = self.pose;
        self.evaluate(self.phase as f32 / 60.0);
        self.phase = 0;
    }
    fn evaluate(&mut self, dt: f32) {
        let fade = self.current.action.fade as f64;
        let w = if self.fade_elapsed >= fade {
            self.outgoing = None;
            1.0
        } else {
            if let Some(old) = &mut self.outgoing {
                old.sample(&mut self.base, u64::MAX, 1.0)
            } else {
                self.base = self.frozen
            }
            (self.fade_elapsed / fade) as f32
        };
        self.current.sample(&mut self.base, u64::MAX, w);
        self.pose = self.base;
        if let Some((layer, mask, weight)) = &mut self.layer {
            layer.sample(&mut self.pose, *mask, *weight)
        }
        if let Some(l) = self.look {
            let rig = &self.current.action.clip.rig;
            let mut bone = Some(l.head);
            let mut q = Quat::IDENTITY;
            let mut neck_to_head = Quat::IDENTITY;
            while let Some(i) = bone {
                if i == l.neck {
                    neck_to_head = q;
                }
                q = self.pose[i].rotation * q;
                bone = rig.bones[i].parent;
            }
            let d = q.conjugate() * l.direction.normalize_or_zero();
            let target = if d == Vec3::ZERO {
                Vec2::ZERO
            } else {
                Vec2::new(
                    (-d.x).atan2(-d.z).clamp(-l.yaw_limit, l.yaw_limit),
                    d.y.clamp(-1.0, 1.0).asin().clamp(-l.pitch_limit, l.pitch_limit),
                )
            };
            self.angles = self.angles.lerp(target, 1.0 - (-l.response * dt).exp());
            let turn = Quat::from_rotation_y(self.angles.x) * Quat::from_rotation_x(self.angles.y);
            let half = Quat::IDENTITY.lerp(turn, 0.5);
            self.pose[l.neck].rotation *= neck_to_head * half * neck_to_head.conjugate();
            self.pose[l.head].rotation *= half;
        }
    }
    pub fn render(&self, alpha: f32, out: &mut Palette) {
        let rig = &self.current.action.clip.rig;
        let t = match self.rate {
            Update::Full => alpha,
            Update::Hold10 => 1.0,
            Update::Interpolate10 => (self.phase as f32 + alpha) / 6.0,
        }
        .clamp(0.0, 1.0);
        let mut local = self.pose;
        out.count = rig.bones.len();
        if t < 1.0 {
            for (i, p) in local[..out.count].iter_mut().enumerate() {
                *p = self.previous[i].mix(*p, t)
            }
        }
        rig.globals(&local, &mut out.globals);
        for (i, b) in rig.bones.iter().enumerate() {
            let m = (out.globals[i] * b.inverse_bind).transpose();
            out.rows[i] = [m.x_axis.to_array(), m.y_axis.to_array(), m.z_axis.to_array()];
        }
    }
}
