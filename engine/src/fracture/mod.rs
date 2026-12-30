//! Runtime fracture. See docs/ai/fracture.md for the fixed-step order and body budget.
use crate::combat::{BLAST_SPEED, Damage};
use crate::core::error::{EngineError, Errors, FRACTURE_RECORD};
use crate::core::event::EventQueue;
use crate::core::pool::{Handle, WhenFull, refill, remake};
use crate::physics::{Bodies, BodiesConfig, Body, BodyDesc, Impact, Layers, Motion, Pose, Shape};
use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub const CAPACITY: usize = 512;
pub const SPAWNS: usize = 64;
pub const DEBRIS: Layers = Layers(1 << 31);
/// Hull points this close to an object's lowest one stand on its floor.
const FLOOR: f32 = 0.01;
/// How far outside its footing a group's centre of mass may lie, metres.
const MARGIN: f32 = 0.02;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Glass,
    Wood,
    Concrete,
    Brick,
    Ceramic,
}
impl Material {
    /// The material of a package's break record: 0 (none given) and 3 concrete, 1 glass, 2 wood,
    /// 4 brick, 5 ceramic. `None` for any other number.
    pub const fn from_code(code: u32) -> Option<Self> {
        Some(match code {
            0 | 3 => Self::Concrete,
            1 => Self::Glass,
            2 => Self::Wood,
            4 => Self::Brick,
            5 => Self::Ceramic,
            _ => return None,
        })
    }
    /// Floor contact a standing fragment needs, per metre of its longest side.
    pub const fn footing(self) -> f32 {
        match self {
            Self::Glass => 0.15,
            Self::Brick | Self::Concrete | Self::Ceramic => 0.1,
            Self::Wood => 0.05,
        }
    }
    pub fn defaults(self) -> (usize, f32) {
        match self {
            Self::Glass => (24, 0.5),
            Self::Wood => (12, 3.5),
            Self::Brick | Self::Concrete => (24, 8.0),
            Self::Ceramic => (16, 0.0),
        }
    }
}

/// Mesh IDs identify whole draw groups, including cut faces. Coordinates stay node-local.
pub struct Record<'a> {
    pub mesh: u32,
    pub hull: &'a [Vec3],
    pub center: Vec3,
    pub radius: f32,
    pub mass: f32,
    pub neighbours: u32,
}

pub struct Definition<'a> {
    pub mesh: u32,
    pub material: Material,
    pub threshold: Option<f32>,
    pub anchors: u32,
    pub break_event: Option<&'a str>,
    pub pieces: &'a [Record<'a>],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    Break,
    Particle,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub object: usize,
    pub effect: Effect,
    pub material: Material,
    pub point: Vec3,
    pub strength: f32,
}

type Id = Handle<Body>;

#[derive(Clone, Copy)]
struct Strike {
    point: Vec3,
    direction: Vec3,
    strength: f32,
    radius: f32,
    solved: bool,
}
struct Piece {
    mesh: u32,
    center: Vec3,
    mass: f32,
    neighbours: u32,
    /// Horizontal extent of the hull points on the object's floor.
    foot: Option<(Vec2, Vec2)>,
    /// Bounds of the hull points.
    bounds: (Vec3, Vec3),
    fixed: BodyDesc,
    dynamic: Option<BodyDesc>,
    body: Option<Id>,
    state: State,
}
struct Object {
    mesh: u32,
    material: Material,
    threshold: f32,
    anchors: u32,
    /// Every anchor is on the floor, so no group is held by a side or the top.
    footed: bool,
    event: Option<String>,
    intact: Option<Id>,
    pose: Pose,
    detached: u32,
    pieces: Vec<Piece>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum State {
    Attached,
    Moving { velocity: [f32; 3], spin: [f32; 3] },
    Rest,
    Gone,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    mesh: u32,
    origin: Transform,
    pieces: Vec<(State, Transform)>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Transform([f32; 3], [f32; 4]);
impl From<Pose> for Transform {
    fn from(p: Pose) -> Self {
        Self(p.position().to_array(), p.rotation().to_array())
    }
}
impl Transform {
    fn pose(self) -> Pose {
        Pose::from_saved(self.0.into(), Quat::from_array(self.1))
    }
    fn valid(self) -> bool {
        Vec3::from(self.0).is_finite() && Quat::from_array(self.1).is_normalized()
    }
}

fn bad(field: impl Into<String>, value: impl ToString, expected: &str) -> EngineError {
    EngineError::new(FRACTURE_RECORD, field.into(), value.to_string(), expected)
}
fn mask(n: usize) -> u32 {
    u32::MAX >> (32 - n)
}

impl Object {
    /// Bits that must fall: cut off from every anchor, or unable to stand on what is left of its foot.
    fn unsupported(&self, removed: u32) -> u32 {
        let mut fall = self.unreachable(removed);
        if !self.footed {
            return fall;
        }
        // shortcut: a thin neck higher up still holds (contact areas are not in the package) and a
        // tilted object is judged in its own frame; needs areas in the format if it shows.
        let mut todo = mask(self.pieces.len()) & !removed & !fall;
        while todo != 0 {
            let mut frontier = todo.isolate_lowest_one();
            let mut group = frontier;
            let (mut mass, mut moment) = (0.0, Vec2::ZERO);
            let (mut lo, mut hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
            let (mut low, mut high, mut contact) = (Vec3::INFINITY, Vec3::NEG_INFINITY, 0.0);
            while frontier != 0 {
                let i = frontier.trailing_zeros() as usize;
                frontier &= frontier - 1;
                let p = &self.pieces[i];
                mass += p.mass;
                moment += Vec2::new(p.center.x, p.center.z) * p.mass;
                (low, high) = (low.min(p.bounds.0), high.max(p.bounds.1));
                if self.anchors & (1 << i) != 0
                    && let Some((a, b)) = p.foot
                {
                    (lo, hi) = (lo.min(a), hi.max(b));
                    contact += (b - a).max_element();
                }
                let next = p.neighbours & todo & !group;
                group |= next;
                frontier |= next;
            }
            let com = moment / mass;
            let thin = contact < self.material.footing() * (high - low).max_element();
            if thin || com.cmplt(lo - MARGIN).any() || com.cmpgt(hi + MARGIN).any() {
                fall |= group;
            }
            todo &= !group;
        }
        fall
    }
    /// Bits still present that no chain of neighbours ties to an anchor. What a save must satisfy.
    fn unreachable(&self, removed: u32) -> u32 {
        let left = mask(self.pieces.len()) & !removed;
        let mut frontier = left & self.anchors;
        let mut seen = frontier;
        while frontier != 0 {
            let i = frontier.trailing_zeros() as usize;
            frontier &= frontier - 1;
            let next = self.pieces[i].neighbours & left & !seen;
            seen |= next;
            frontier |= next;
        }
        left & !seen
    }
    fn owns(&self, h: Id) -> bool {
        self.intact == Some(h) || self.pieces.iter().any(|p| p.state == State::Attached && p.body == Some(h))
    }
}

/// The queue holds detached pieces in birth order, including sleeping visuals.
pub struct Fractures {
    objects: Vec<Object>,
    pool: VecDeque<(usize, usize)>,
    pub events: EventQueue<Event>,
    evicted: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FracturesSave {
    objects: Vec<Saved>,
    handles: Vec<Vec<Option<Id>>>,
    pool: Vec<(usize, usize)>,
}
impl Fractures {
    pub fn new(event_capacity: usize) -> Self {
        Self {
            objects: Vec::new(),
            pool: VecDeque::with_capacity(CAPACITY),
            events: EventQueue::new(event_capacity, WhenFull::RecycleOldest),
            evicted: 0,
        }
    }

    /// Take ownership of an intact body after validating all records. Call only at load.
    pub fn add(&mut self, bodies: &Bodies, body: Id, d: Definition<'_>) -> Result<usize, Errors> {
        let mut errors = Vec::new();
        let n = d.pieces.len();
        if !(2..=32).contains(&n) {
            errors.push(bad("pieces", n, "2..32"));
        }
        let bits = mask(n.clamp(1, 32));
        if d.anchors & !bits != 0 {
            errors.push(bad("anchors", d.anchors, "local bits"));
        }
        let threshold = d.threshold.unwrap_or(d.material.defaults().1);
        if !threshold.is_finite() || threshold < 0.0 {
            errors.push(bad("threshold", threshold, "finite, >= 0"));
        }
        if d.break_event.is_some_and(|s| s.trim().is_empty()) {
            errors.push(bad("break_event", "empty", "nonempty name"));
        }
        let parent = bodies.get(body);
        if parent.is_none() || self.objects.iter().any(|o| o.intact == Some(body)) {
            errors.push(bad("body", "missing or duplicate", "live unique body"));
        }
        let mass: f32 = d.pieces.iter().map(|p| p.mass).sum();
        if !mass.is_finite() || parent.is_some_and(|b| b.mass() > 0.0 && (b.mass() - mass).abs() > b.mass() * 0.0001) {
            errors.push(bad("mass sum", mass, "finite, within 0.01% of dynamic body mass"));
        }
        // BodyDesc exposes density only. Measure each hull's actual volume once, including hull expansion.
        let mut probe = Bodies::new(BodiesConfig { bodies: 1, contacts: 1, joints: 1, ..Default::default() });
        let mut pieces = Vec::with_capacity(n.min(32));
        let origin = Pose::at(Vec3::ZERO);
        let floor = d.pieces.iter().flat_map(|p| p.hull).map(|v| v.y).fold(f32::INFINITY, f32::min);
        for (i, p) in d.pieces.iter().take(32).enumerate() {
            if p.neighbours & (!bits | (1 << i)) != 0
                || d.pieces.iter().take(32).enumerate().any(|(j, q)| (p.neighbours >> j) & 1 != (q.neighbours >> i) & 1)
            {
                errors.push(bad(format!("piece {i} neighbours"), p.neighbours, "symmetric, local, no self edge"));
            }
            if !p.center.is_finite() {
                errors.push(bad(format!("piece {i} center"), p.center, "finite"));
            }
            if !p.radius.is_finite() || p.radius <= 0.0 {
                errors.push(bad(format!("piece {i} radius"), p.radius, "finite, > 0"));
            }
            if !p.mass.is_finite() || p.mass <= 0.0 {
                errors.push(bad(format!("piece {i} mass"), p.mass, "finite, > 0"));
            }
            let shape = match Shape::hull(p.hull) {
                Ok(s) => s,
                Err(e) => {
                    errors.push(bad(format!("piece {i} hull"), e, "valid 3D hull"));
                    continue;
                }
            };
            let mut fixed = BodyDesc::fixed(shape.clone(), origin);
            if d.material == Material::Glass {
                // Shards share faces with the pane: colliding, they wedge in place and hang there.
                fixed.collides_with = Layers(!DEBRIS.0);
            }
            let foot = p.hull.iter().filter(|v| v.y <= floor + FLOOR).fold(None, |f, v| {
                let v = Vec2::new(v.x, v.z);
                Some(f.map_or((v, v), |(lo, hi): (Vec2, Vec2)| (lo.min(v), hi.max(v))))
            });
            let dynamic = if p.radius < 0.03 {
                None
            } else {
                let h = probe.spawn(&BodyDesc::dynamic(shape.clone(), 1.0, origin).unwrap()).unwrap();
                let volume = probe.get(h).unwrap().mass();
                probe.despawn(h);
                match BodyDesc::dynamic(shape, p.mass / volume, origin) {
                    Ok(mut desc) => {
                        desc.layers = DEBRIS;
                        desc.collides_with = Layers(!DEBRIS.0);
                        Some(desc)
                    }
                    Err(e) => {
                        errors.push(bad(format!("piece {i} density"), e, "valid density"));
                        continue;
                    }
                }
            };
            pieces.push(Piece {
                mesh: p.mesh,
                center: p.center,
                mass: p.mass,
                neighbours: p.neighbours,
                foot,
                bounds: p.hull.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(l, h), &v| (l.min(v), h.max(v))),
                fixed,
                dynamic,
                body: None,
                state: State::Attached,
            });
        }
        if !errors.is_empty() {
            return Err(errors.into());
        }
        let id = self.objects.len();
        let footed = pieces.iter().enumerate().all(|(i, p)| d.anchors & (1 << i) == 0 || p.foot.is_some());
        self.objects.push(Object {
            mesh: d.mesh,
            material: d.material,
            threshold,
            anchors: d.anchors,
            footed,
            event: d.break_event.map(str::to_owned),
            intact: Some(body),
            pose: parent.unwrap().pose(),
            detached: 0,
            pieces,
        });
        Ok(id)
    }
    pub fn detached(&self, id: usize) -> u32 {
        self.objects[id].detached
    }
    pub fn masses(&self, id: usize) -> (f32, f32) {
        let mut result = (0.0, 0.0);
        for p in &self.objects[id].pieces {
            if p.state == State::Attached {
                result.0 += p.mass;
            } else {
                result.1 += p.mass;
            }
        }
        result
    }
    pub fn damage(&mut self, b: &mut Bodies, d: &Damage, radius: f32) -> bool {
        let Some(h) = b.handle(d.target) else { return false };
        self.hit(b, h, Strike { point: d.point, direction: d.direction, strength: d.impulse, radius, solved: false })
    }
    pub fn impact(&mut self, b: &mut Bodies, d: &Impact, radius: f32) -> bool {
        let other = b.handle(d.other);
        let strike = Strike { point: d.point, direction: d.normal, strength: d.impulse, radius, solved: true };
        let first = self.hit(b, d.body, strike);
        other.is_some_and(|h| self.hit(b, h, Strike { direction: -d.normal, ..strike })) || first
    }
    pub fn break_event(&mut self, b: &mut Bodies, name: &str) -> usize {
        let mut count = 0;
        for i in 0..self.objects.len() {
            if self.objects[i].event.as_deref() == Some(name) && self.objects[i].intact.is_some() {
                let point = b.get(self.objects[i].intact.unwrap()).unwrap().center();
                self.release(
                    b,
                    i,
                    Strike { point, direction: Vec3::ZERO, strength: 0.0, radius: f32::INFINITY, solved: false },
                    None,
                );
                count += 1;
            }
        }
        count
    }
    fn hit(&mut self, b: &mut Bodies, h: Id, strike: Strike) -> bool {
        let Strike { point, direction: dir, strength, radius, .. } = strike;
        if !point.is_finite() || !dir.is_finite() || !strength.is_finite() || !radius.is_finite() || radius < 0.0 {
            return false;
        }
        let Some(i) = self.objects.iter().position(|o| o.owns(h) && strength > o.threshold) else { return false };
        self.release(b, i, strike, None);
        true
    }
    /// The material of the object `h` belongs to, and whether that object is still whole. `None` for
    /// bodies without a fracture record and for loose pieces.
    pub fn part(&self, h: Handle<Body>) -> Option<(Material, bool)> {
        self.objects.iter().find(|o| o.owns(h)).map(|o| (o.material, o.intact == Some(h)))
    }
    /// An explosion at `center` hits the object of body `h` with `strength` N s at its nearest point.
    /// `impulse_at(metres)` is what reaches a piece that far away: more than the threshold detaches it,
    /// and every piece that comes loose flies away from `center`, at most `BLAST_SPEED`.
    pub fn blast(
        &mut self,
        b: &mut Bodies,
        h: Handle<Body>,
        center: Vec3,
        strength: f32,
        impulse_at: &dyn Fn(f32) -> f32,
    ) -> bool {
        if !center.is_finite() || !strength.is_finite() {
            return false;
        }
        let Some(i) = self.objects.iter().position(|o| o.owns(h) && strength > o.threshold) else { return false };
        let strike = Strike { point: center, direction: Vec3::ZERO, strength, radius: 0.0, solved: false };
        self.release(b, i, strike, Some(impulse_at))
    }
    /// False when nothing came loose: only a blast on an object that is broken already.
    fn release(&mut self, b: &mut Bodies, id: usize, strike: Strike, blast: Option<&dyn Fn(f32) -> f32>) -> bool {
        let Strike { point, direction, strength, radius, solved } = strike;
        let o = &mut self.objects[id];
        let parent = o.intact.and_then(|h| b.get(h));
        if let Some(body) = parent {
            o.pose = body.pose();
        }
        let world = |center: Vec3| o.pose.position() + o.pose.rotation() * center;
        let mut direct = 0;
        let mut nearest = (f32::INFINITY, 0);
        for (i, p) in o.pieces.iter().enumerate() {
            if p.state != State::Attached {
                continue;
            }
            let distance = point.distance_squared(world(p.center));
            let hit = match blast {
                Some(impulse_at) => impulse_at(distance.sqrt()) > o.threshold,
                None => distance <= radius * radius,
            };
            if hit || o.material == Material::Ceramic {
                direct |= 1 << i;
            }
            // Same order as the distance, without |point|^2, which overflows for a far point.
            let arm = o.pose.rotation() * p.center;
            let rank = arm.dot(arm - 2.0 * (point - o.pose.position()));
            if rank < nearest.0 {
                nearest = (rank, 1 << i);
            }
        }
        if direct == 0 {
            // A blast asks once for each standing piece: those out of reach must not fall one by one.
            if blast.is_some() && o.intact.is_none() {
                return false;
            }
            direct = nearest.1;
        }
        let removed = direct | o.unsupported(o.detached | direct);
        o.detached |= removed;
        let mass: f32 = o.pieces.iter().enumerate().filter(|(i, _)| direct & (1 << i) != 0).map(|(_, p)| p.mass).sum();
        let impulse = direction.normalize_or_zero() * strength;
        let kick = impulse / mass;
        // Physics already applied the contact impulse. Redistribute it to directly hit fragments.
        let inherited =
            parent.filter(|body| solved && body.mass() > 0.0).map_or(Vec3::ZERO, |body| impulse / body.mass());
        let event = Event { object: id, effect: Effect::Break, material: o.material, point, strength };
        self.events.push(event);
        for (i, p) in o.pieces.iter_mut().enumerate() {
            if removed & (1 << i) == 0 {
                continue;
            }
            let center = world(p.center);
            p.fixed.pose = o.pose;
            if p.dynamic.is_none() {
                self.events.push(Event { effect: Effect::Particle, point: center, ..event });
                p.state = State::Gone;
            } else {
                let mut velocity = parent.map_or(Vec3::ZERO, |body| body.velocity_at(center)) - inherited;
                if let Some(impulse_at) = blast {
                    let speed = (impulse_at(point.distance(center)) / p.mass).min(BLAST_SPEED);
                    velocity += (center - point).try_normalize().unwrap_or(Vec3::Y) * speed;
                } else if direct & (1 << i) != 0 {
                    velocity += kick;
                }
                let spin = parent.map_or(Vec3::ZERO, Body::spin);
                p.state = State::Moving { velocity: velocity.into(), spin: spin.into() };
            }
        }
        // A piece sleeping on what just left would stay in the air: wake every loose sleeper.
        let mut woken = 0;
        for (i, p) in o.pieces.iter_mut().enumerate() {
            let asleep = match p.state {
                State::Rest => true,
                State::Moving { .. } => p.body.and_then(|h| b.get(h)).is_some_and(Body::is_asleep),
                _ => false,
            };
            if asleep && removed & (1 << i) == 0 {
                if let Some(h) = p.body.take() {
                    p.fixed.pose = b.get(h).unwrap().pose();
                    b.despawn(h);
                }
                p.state = State::Moving { velocity: [0.0; 3], spin: [0.0; 3] };
                woken |= 1 << i;
            }
        }
        self.pool.retain(|&(a, k)| a != id || woken & (1 << k) == 0);
        if let Some(h) = o.intact.take() {
            b.despawn(h);
        }
        for (i, p) in o.pieces.iter_mut().enumerate() {
            if removed & (1 << i) != 0
                && let Some(h) = p.body.take()
            {
                b.despawn(h);
            }
        }
        true
    }

    /// Once per step, after consuming all hits. Returns the number of new bodies.
    pub fn step(&mut self, b: &mut Bodies) -> usize {
        self.step_with_limit(b, SPAWNS)
    }
    #[doc(hidden)]
    pub fn step_with_limit(&mut self, b: &mut Bodies, limit: usize) -> usize {
        for &(id, i) in &self.pool {
            let p = &mut self.objects[id].pieces[i];
            if let Some(h) = p.body
                && let Some(body) = b.get(h)
                && body.is_asleep()
            {
                p.fixed.pose = body.pose();
                p.state = State::Rest;
                p.body = None;
                b.despawn(h);
            }
        }
        let mut count = 0;
        for id in 0..self.objects.len() {
            if self.objects[id].intact.is_some() {
                continue;
            }
            // A half-spawned object looks torn: part of it falls while the rest hangs for a tick.
            let waiting = |p: &&Piece| p.body.is_none() && matches!(p.state, State::Attached | State::Moving { .. });
            if count > 0 && count + self.objects[id].pieces.iter().filter(waiting).count() > limit {
                continue;
            }
            for i in 0..self.objects[id].pieces.len() {
                if count == limit {
                    return count;
                }
                let o = &mut self.objects[id];
                let p = &mut o.pieces[i];
                if p.body.is_some() {
                    continue;
                }
                let desc = match p.state {
                    State::Attached => {
                        p.fixed.pose = o.pose;
                        &p.fixed
                    }
                    State::Moving { velocity, spin } => {
                        let d = p.dynamic.as_mut().unwrap();
                        d.pose = p.fixed.pose;
                        d.velocity = velocity.into();
                        d.spin = spin.into();
                        d
                    }
                    _ => continue,
                };
                let moving = matches!(p.state, State::Moving { .. });
                let desc = desc.clone();
                if moving && self.pool.len() == CAPACITY {
                    let pos = self
                        .pool
                        .iter()
                        .position(|&(a, k)| self.objects[a].pieces[k].state == State::Rest)
                        .unwrap_or(0);
                    self.recycle(b, pos);
                }
                let mut h = b.spawn(&desc);
                if h.is_none()
                    && let Some(pos) = self.pool.iter().position(|&(a, k)| self.objects[a].pieces[k].body.is_some())
                {
                    self.recycle(b, pos);
                    h = b.spawn(&desc);
                }
                let Some(h) = h else { return count };
                self.objects[id].pieces[i].body = Some(h);
                if moving {
                    self.pool.push_back((id, i));
                }
                count += 1;
            }
        }
        count
    }
    /// Loose pieces removed to make room for newer ones, since `new`. Not part of a save.
    pub fn evicted(&self) -> u64 {
        self.evicted
    }
    fn recycle(&mut self, b: &mut Bodies, pos: usize) {
        self.evicted += 1;
        let (id, i) = self.pool.remove(pos).unwrap();
        let p = &mut self.objects[id].pieces[i];
        if let Some(h) = p.body.take() {
            b.despawn(h);
        }
        p.state = State::Gone;
    }
    pub fn draw(&self, b: &Bodies, alpha: f32, mut emit: impl FnMut(u32, Pose)) {
        for o in &self.objects {
            if let Some(h) = o.intact {
                emit(o.mesh, b.get(h).unwrap().pose_between(alpha));
            } else {
                for p in &o.pieces {
                    if p.state == State::Gone {
                        continue;
                    }
                    let pose = if let Some(body) = p.body.and_then(|h| b.get(h)) {
                        body.pose_between(alpha)
                    } else if p.state == State::Attached {
                        o.pose
                    } else {
                        p.fixed.pose
                    };
                    emit(p.mesh, pose);
                }
            }
        }
    }
    /// Save between steps. An empty piece list means the parent is intact.
    pub fn save(&self, b: &Bodies) -> Vec<Saved> {
        self.save_over(b, Vec::new())
    }
    /// `save` in the memory of an older one.
    fn save_over(&self, b: &Bodies, old: Vec<Saved>) -> Vec<Saved> {
        remake(old, self.objects.iter(), |old, o| {
            let room = o.pieces.len();
            if let Some(h) = o.intact {
                let pieces = refill(old.pieces, room, []);
                return Saved { mesh: o.mesh, origin: b.get(h).unwrap().pose().into(), pieces };
            }
            let piece = |p: &Piece| {
                if let Some(body) = p.body.and_then(|h| b.get(h))
                    && matches!(p.state, State::Moving { .. })
                {
                    let moving = State::Moving { velocity: body.velocity().into(), spin: body.spin().into() };
                    return (moving, body.pose().into());
                }
                (p.state, p.fixed.pose.into())
            };
            Saved { mesh: o.mesh, origin: o.pose.into(), pieces: refill(old.pieces, room, o.pieces.iter().map(piece)) }
        })
    }
    /// Restore into a freshly registered scene. No mutation on invalid input.
    pub fn restore(&mut self, saved: &[Saved], b: &mut Bodies) -> Result<(), Errors> {
        self.validate(saved)?;
        self.apply(Some(b), saved);
        Ok(())
    }

    pub fn save_with_bodies(&self, b: &Bodies) -> FracturesSave {
        self.save_with_bodies_over(b, None)
    }

    /// `save_with_bodies` in the memory of an older one.
    pub(crate) fn save_with_bodies_over(&self, b: &Bodies, old: Option<FracturesSave>) -> FracturesSave {
        let (objects, handles, pool) = old.map(|o| (o.objects, o.handles, o.pool)).unwrap_or_default();
        FracturesSave {
            objects: self.save_over(b, objects),
            handles: remake(handles, self.objects.iter(), |old, o| {
                let pieces = if o.intact.is_some() { &[][..] } else { &o.pieces[..] };
                let bodies = pieces.iter().map(|p| p.body);
                refill(old, o.pieces.len().max(1), o.intact.map(Some).into_iter().chain(bodies))
            }),
            pool: refill(pool, CAPACITY, self.pool.iter().copied()),
        }
    }

    /// After Bodies::restore, on a freshly registered scene.
    pub fn adopt(&mut self, s: &FracturesSave, b: &Bodies) -> Result<(), Errors> {
        self.validate(&s.objects)?;
        let bad = || vec![bad("piece handles or order", "invalid", "matching restored bodies")];
        if s.handles.len() != self.objects.len() || s.pool.len() > CAPACITY {
            return Err(bad().into());
        }
        let mut seen = std::collections::HashSet::new();
        let mut queued = std::collections::HashSet::new();
        for (id, (o, handles)) in s.objects.iter().zip(&s.handles).enumerate() {
            if handles.len() != o.pieces.len().max(1) {
                return Err(bad().into());
            }
            for (i, &h) in handles.iter().enumerate() {
                let (state, t) = if o.pieces.is_empty() {
                    if h.is_none() {
                        return Err(bad().into());
                    }
                    (None, o.origin)
                } else {
                    let (state, t) = o.pieces[i];
                    if matches!(state, State::Gone | State::Rest) && h.is_some() {
                        return Err(bad().into());
                    }
                    if state == State::Rest || (matches!(state, State::Moving { .. }) && h.is_some()) {
                        queued.insert((id, i));
                    }
                    (Some(state), t)
                };
                let fits = |body: &Body| {
                    Transform::from(body.pose()) == t
                        && match state {
                            Some(State::Attached) => body.motion() != Motion::Dynamic,
                            Some(State::Moving { velocity, spin }) => {
                                body.motion() == Motion::Dynamic
                                    && body.velocity() == Vec3::from(velocity)
                                    && body.spin() == Vec3::from(spin)
                            }
                            _ => true,
                        }
                };
                if let Some(h) = h
                    && (!seen.insert(h) || !b.get(h).is_some_and(fits))
                {
                    return Err(bad().into());
                }
            }
        }
        if !s.pool.iter().all(|key| queued.remove(key)) || !queued.is_empty() {
            return Err(bad().into());
        }
        self.apply(None, &s.objects);
        for (o, handles) in self.objects.iter_mut().zip(&s.handles) {
            if o.intact.is_some() {
                o.intact = handles[0]
            } else {
                for (p, &h) in o.pieces.iter_mut().zip(handles) {
                    p.body = h;
                }
            }
        }
        self.pool.clear();
        self.pool.extend(&s.pool);
        self.events.clear();
        Ok(())
    }
    fn validate(&self, saved: &[Saved]) -> Result<(), Errors> {
        let mut errors = Vec::new();
        if saved.len() != self.objects.len() {
            errors.push(bad("object count", saved.len(), "same scene"));
        }
        let mut resting = 0;
        for (id, (o, s)) in self.objects.iter().zip(saved).enumerate() {
            if o.intact.is_none()
                || s.mesh != o.mesh
                || !s.origin.valid()
                || (!s.pieces.is_empty() && s.pieces.len() != o.pieces.len())
            {
                errors.push(bad("saved object", id, "fresh matching object and valid pose"));
                continue;
            }
            let mut removed = 0;
            for (i, (state, t)) in s.pieces.iter().enumerate() {
                if *state != State::Attached {
                    removed |= 1 << i;
                }
                let valid = match state {
                    State::Moving { velocity, spin } => {
                        o.pieces[i].dynamic.is_some()
                            && Vec3::from(*velocity).is_finite()
                            && Vec3::from(*spin).is_finite()
                    }
                    State::Rest => {
                        resting += 1;
                        o.pieces[i].dynamic.is_some()
                    }
                    _ => true,
                };
                if !t.valid() || !valid {
                    errors.push(bad(format!("saved object {id} piece"), i, "valid motion and pose"));
                }
            }
            if !s.pieces.is_empty() && (removed == 0 || o.unreachable(removed) != 0) {
                errors.push(bad("saved connectivity", id, "only supported pieces attached"));
            }
        }
        if resting > CAPACITY {
            errors.push(bad("resting pieces", resting, "<= 512"));
        }
        if !errors.is_empty() {
            return Err(errors.into());
        }
        Ok(())
    }
    fn apply(&mut self, mut bodies: Option<&mut Bodies>, saved: &[Saved]) {
        for (id, (o, s)) in self.objects.iter_mut().zip(saved).enumerate() {
            o.pose = s.origin.pose();
            if s.pieces.is_empty() {
                if let Some(b) = bodies.as_deref_mut() {
                    b.teleport(o.intact.unwrap(), o.pose);
                }
                continue;
            }
            let h = o.intact.take().unwrap();
            if let Some(b) = bodies.as_deref_mut() {
                b.despawn(h);
            }
            for (i, (state, t)) in s.pieces.iter().enumerate() {
                let p = &mut o.pieces[i];
                p.state = *state;
                p.fixed.pose = t.pose();
                if *state != State::Attached {
                    o.detached |= 1 << i;
                }
                if *state == State::Rest {
                    self.pool.push_back((id, i));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
