//! The set of rigid bodies and the step that moves them.
//!
//! Order of a step: find pairs, make contacts, solve, move, put quiet groups to sleep, report impacts.
//! Bodies are addressed by pool slot in every array here; slot `capacity` stands for the static world.

mod save;
use glam::{DVec3, Mat3, Mat3A, Quat, Vec3, Vec3A};
pub use save::BodiesSave;

use super::body::{Body, BodyDesc, MAX_PARTS, Motion};
use super::bvh::MovingBox;
use super::contact::{MARGIN, Point, Points, Side, collide, triangle_normal};
use super::joint::{Joint, JointDesc};
use super::narrow::{self, Cloud, Convex, Warm};
use super::shape::{Aabb, Collider, Kind, Pose, Shape, SurfaceId};
use super::solver::{self, Drift, Impulses, Mover, Row, SUBSTEPS, Setup, Speed};
use super::world::{Filter, ObjectId, Scene, StaticWorld, Target, sweep_free_one};
use crate::core::error::{AngineError, JOINT_INVALID};
use crate::core::event::EventQueue;
use crate::core::pool::{Handle, Pool, WhenFull};
use crate::core::step::FixedStep;

/// Below this speed of its fastest point a body counts as still, metres per second.
const STILL_SPEED: f32 = 0.05;
/// A group of touching bodies sleeps after this many seconds without motion.
const STILL_SECONDS: f32 = 0.5;
/// `still` of a body that was just woken: it sleeps again soon unless it starts to move.
const WOKEN: f32 = 0.4;
/// A body that has moved less than this since its contacts were made keeps them: only the gaps are
/// updated. Well below the contact margin, so nothing new can touch in the meantime. Metres.
const STEADY_DRIFT: f32 = 0.004;
const NONE: u32 = u32::MAX;
/// Contact key of the triangle mesh as a whole.
const MESH: u32 = u32::MAX;
const SOLID: u32 = 1 << 31;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Material {
    /// 0 is ice, 1 is rubber. The pair uses the geometric mean.
    pub friction: f32,
    /// 0 does not bounce, 1 keeps all speed. The pair uses the larger value.
    pub bounce: f32,
}

impl Material {
    pub const DEFAULT: Self = Self { friction: 0.6, bounce: 0.0 };
}

/// Capacities are fixed: everything is allocated in `Bodies::new`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BodiesConfig {
    pub bodies: usize,
    pub joints: usize,
    /// Near shape pairs, touching or not. About 5 per body in a dense pile.
    pub contacts: usize,
    /// Metres per second squared.
    pub gravity: Vec3,
    /// Slower impacts are not reported, metres per second.
    pub impact_speed: f32,
}

impl Default for BodiesConfig {
    fn default() -> Self {
        Self { bodies: 256, joints: 32, contacts: 2048, gravity: Vec3::new(0.0, -9.81, 0.0), impact_speed: 0.5 }
    }
}

/// Two objects hit each other in this step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Impact {
    pub body: Handle<Body>,
    /// `ObjectId::Moving` when the other side is a body: `Bodies::handle` gives its handle.
    pub other: ObjectId,
    /// Newton seconds along the normal.
    pub impulse: f32,
    /// Closing speed, metres per second.
    pub speed: f32,
    pub point: Vec3,
    /// From `other` towards `body`.
    pub normal: Vec3,
    pub surface: SurfaceId,
    pub other_surface: SurfaceId,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BodyStats {
    /// Dynamic bodies that took part in the last step.
    pub awake: usize,
    pub contacts: usize,
    /// Contacts lost since the start because `BodiesConfig::contacts` was too small. Must stay 0.
    pub dropped_contacts: u64,
    /// Spawns refused since the start: pool full, or a value that is not finite.
    pub rejected: u64,
    /// Sleeping pieces removed since the start to make room.
    pub recycled: u64,
}

/// A touching pair, kept from step to step.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
struct Contact {
    /// Shape of `a` (slot * 4 + part) and what it touches.
    key: (u32, u32),
    a: u32,
    b: u32,
    normal: Vec3,
    points: [Point; 4],
    /// The points on the surfaces of `a` and `b`, each in the frame of its body from the mass centre.
    anchors: [(Vec3, Vec3); 4],
    /// 0 for a near pair without contact, remembered so that it is not tested again.
    count: u32,
    impulses: Impulses,
    warm: Warm,
    touching: bool,
    object: ObjectId,
    surfaces: [SurfaceId; 2],
}

/// One shape in the world, ready for collision.
struct Solid<'a> {
    shape: &'a Shape,
    rotation: Quat,
    full: &'a Cloud,
    core: &'a Cloud,
}

impl Solid<'_> {
    fn side(&self, dir: Vec3) -> Side<'_> {
        let (normal, corners) = self.shape.face(self.rotation.conjugate() * dir);
        Side { full: self.full.view(), normal: self.rotation * normal, corners }
    }
}

struct Clouds {
    full: Cloud,
    core: Cloud,
    /// False after the collider moved.
    fresh: bool,
}

impl Clouds {
    fn new(c: &Collider) -> Self {
        Self { full: c.shape().cloud(c.pose()), core: c.shape().core(c.pose()), fresh: true }
    }
    fn solid<'a>(&'a self, c: &'a Collider) -> Solid<'a> {
        Solid { shape: c.shape(), rotation: c.pose().rotation(), full: &self.full, core: &self.core }
    }
}

/// The contacts of the last step, found by key. Open addressing, rebuilt every step.
struct Table {
    slots: Vec<u32>,
}

impl Table {
    fn start(&self, key: (u32, u32)) -> usize {
        let mixed = (u64::from(key.0) << 32 | u64::from(key.1)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        (mixed >> 32) as usize & (self.slots.len() - 1)
    }
    fn fill(&mut self, contacts: &[Contact]) {
        self.slots.fill(NONE);
        for (i, c) in contacts.iter().enumerate() {
            let mut at = self.start(c.key);
            while self.slots[at] != NONE {
                at = (at + 1) & (self.slots.len() - 1);
            }
            self.slots[at] = i as u32;
        }
    }
    fn find_any<'a>(&self, contacts: &'a [Contact], key: (u32, u32)) -> Option<&'a Contact> {
        let mut at = self.start(key);
        while self.slots[at] != NONE {
            let c = &contacts[self.slots[at] as usize];
            if c.key == key {
                return Some(c);
            }
            at = (at + 1) & (self.slots.len() - 1);
        }
        None
    }
    /// The contact with this key whose direction is closest to `normal`.
    fn find<'a>(&self, contacts: &'a [Contact], key: (u32, u32), normal: Vec3) -> Option<&'a Contact> {
        let mut best: Option<&Contact> = None;
        let mut at = self.start(key);
        while self.slots[at] != NONE {
            let c = &contacts[self.slots[at] as usize];
            let fit = c.normal.dot(normal);
            if c.key == key && fit > 0.9 && best.is_none_or(|b| fit > b.normal.dot(normal)) {
                best = Some(c);
            }
            at = (at + 1) & (self.slots.len() - 1);
        }
        best
    }
}

pub struct Bodies {
    /// Changing it does not wake sleeping bodies.
    pub gravity: Vec3,
    config: BodiesConfig,
    pool: Pool<Body>,
    joints: Pool<Joint>,
    materials: Vec<Material>,
    stats: BodyStats,
    spawned: u64,
    /// `serial` of the world of the last step.
    world: u64,
    groups: u32,

    // One entry per collider, in the same order.
    colliders: Vec<Collider>,
    places: Vec<Pose>,
    clouds: Vec<Clouds>,

    // By slot.
    handles: Vec<Option<Handle<Body>>>,
    bounds: Vec<Aabb>,
    movers: Vec<Mover>,
    speeds: Vec<Speed>,
    drifts: Vec<Drift>,
    parent: Vec<u32>,
    still: Vec<f32>,

    /// Centre and rotation at the last full contact update.
    marks: Vec<Option<(Vec3, Quat)>>,
    steady: Vec<bool>,
    /// Start and count of each body's contacts with the static world in `last_contacts`.
    world_contacts: Vec<(u32, u32)>,
    /// False when contacts were moved since `world_contacts` was written.
    ranges_hold: bool,

    /// Slots sorted by the low x of their bounds.
    order: Vec<u32>,
    pairs: Vec<(u32, u32)>,
    awake: Vec<u32>,
    contacts: Vec<Contact>,
    last_contacts: Vec<Contact>,
    /// Contacts between sleeping bodies, kept for the moment they wake.
    sleeping_contacts: Vec<Contact>,
    table: Table,
    rows: Vec<Row>,
}

impl Bodies {
    pub fn new(config: BodiesConfig) -> Self {
        let n = config.bodies;
        let list = || Vec::with_capacity(config.contacts);
        Self {
            gravity: config.gravity,
            config,
            pool: Pool::new(n, WhenFull::Skip),
            joints: Pool::new(config.joints, WhenFull::Skip),
            materials: Vec::new(),
            stats: BodyStats::default(),
            spawned: 0,
            world: 0,
            groups: 0,
            colliders: Vec::with_capacity(n * MAX_PARTS),
            places: Vec::with_capacity(n * MAX_PARTS),
            clouds: Vec::with_capacity(n * MAX_PARTS),
            handles: vec![None; n],
            bounds: vec![Aabb::EMPTY; n],
            movers: vec![Mover::FIXED; n + 1],
            speeds: vec![Speed::default(); n + 1],
            drifts: vec![Drift::default(); n + 1],
            parent: vec![0; n + 1],
            still: vec![0.0; n + 1],
            marks: vec![None; n],
            steady: vec![false; n],
            world_contacts: vec![(0, 0); n],
            ranges_hold: false,
            order: Vec::with_capacity(n),
            pairs: Vec::with_capacity(config.contacts),
            awake: Vec::with_capacity(n),
            contacts: list(),
            last_contacts: list(),
            sleeping_contacts: list(),
            table: Table { slots: vec![NONE; (2 * config.contacts).next_power_of_two().max(2)] },
            rows: Vec::with_capacity(config.contacts),
        }
    }

    // ------------------------------------------------------------ bodies

    /// Friction and bounce of a surface, static world included. For loading: may allocate.
    pub fn set_material(&mut self, surface: SurfaceId, material: Material) {
        let i = usize::from(surface.0);
        if i >= self.materials.len() {
            self.materials.resize(i + 1, Material::DEFAULT);
        }
        self.materials[i] = material;
    }

    /// `None` when the pool is full and no piece sleeps, or a value of `desc` is not finite.
    /// Never allocates.
    pub fn spawn(&mut self, desc: &BodyDesc) -> Option<Handle<Body>> {
        if !desc.is_usable() {
            self.stats.rejected += 1;
            return None;
        }
        let stats = self.pool.stats();
        if self.pool.len() == stats.capacity - stats.retired {
            // Removing a piece wakes its pile, so pieces that lay still until now count as well.
            let sleeping = self.pool.iter().filter(|(_, b)| b.piece && (b.asleep || b.still >= WOKEN));
            let Some((oldest, _)) = sleeping.min_by_key(|(_, b)| b.born) else {
                self.stats.rejected += 1;
                return None;
            };
            self.despawn(oldest);
            self.stats.recycled += 1;
            // A final-generation piece retires its slot instead of freeing it.
            if self.pool.stats().retired != stats.retired {
                self.stats.rejected += 1;
                return None;
            }
        }
        let (mass, center, inertia) = desc.mass();
        let dynamic = desc.motion == Motion::Dynamic;
        let mut body = Body {
            motion: desc.motion,
            pose: desc.pose,
            last_pose: desc.pose,
            velocity: desc.velocity,
            spin: desc.spin,
            center,
            mass: if dynamic { mass } else { 0.0 },
            inv_mass: if dynamic { 1.0 / mass } else { 0.0 },
            inertia,
            inv_inertia: if dynamic { inertia.inverse() } else { Mat3::ZERO },
            keep_spin: 1.0 / (1.0 + desc.spin_damping * solver::substep_seconds()),
            collides_with: desc.collides_with,
            layers: desc.layers,
            parts: [NONE; MAX_PARTS],
            part_count: 0,
            reach: 0.0,
            fast: desc.fast,
            piece: desc.piece,
            asleep: false,
            still: 0.0,
            group: 0,
            born: self.spawned,
            joints: 0,
            ignores: NONE,
        };
        self.spawned += 1;
        let middle = body.center();
        let first = self.colliders.len() as u32;
        for (shape, place) in desc.parts.iter().flatten() {
            let mut c = Collider::new(0, shape.clone(), desc.pose.then(*place));
            (c.layers, c.surface) = (desc.layers, desc.surface);
            let clouds = Clouds::new(&c);
            let (points, radius) = (clouds.full.view().points, clouds.full.view().radius as f32);
            for p in points {
                body.reach = body.reach.max(p.as_vec3().distance(middle) + radius);
            }
            body.parts[body.part_count as usize] = first + body.part_count;
            body.part_count += 1;
            self.colliders.push(c);
            self.places.push(*place);
            self.clouds.push(clouds);
        }
        let handle = self.pool.spawn(body).expect("room was made above");
        for c in &mut self.colliders[first as usize..] {
            c.id = handle.slot() as u32;
        }
        self.handles[handle.slot()] = Some(handle);
        self.marks[handle.slot()] = None;
        self.order.push(handle.slot() as u32);
        Some(handle)
    }

    /// Removes the body and its joints, and wakes what rested on it. Does nothing for a stale handle.
    pub fn despawn(&mut self, body: Handle<Body>) {
        if !self.pool.contains(body) {
            return;
        }
        self.wake_touching(body);
        let slot = body.slot() as u32;
        loop {
            let joint = self.joints.iter().find(|(_, j)| j.a == body || j.b == Some(body)).map(|j| j.0);
            let Some(joint) = joint else { break };
            self.remove_joint(joint);
        }
        let gone = self.pool.despawn(body).expect("checked above");
        // Highest index first, so the parts still to go do not move.
        let mut parts = gone.parts;
        parts[..gone.part_count as usize].sort_unstable_by(|a, b| b.cmp(a));
        for &i in &parts[..gone.part_count as usize] {
            let last = self.colliders.len() as u32 - 1;
            self.colliders.swap_remove(i as usize);
            self.places.swap_remove(i as usize);
            self.clouds.swap_remove(i as usize);
            if i != last {
                let owner = self.handles[self.colliders[i as usize].id as usize].expect("collider has an owner");
                let owner = self.pool.get_mut(owner).expect("collider has an owner");
                *owner.parts.iter_mut().find(|p| **p == last).expect("listed by its owner") = i;
            }
        }
        self.handles[slot as usize] = None;
        self.order.retain(|&s| s != slot);
        self.ranges_hold = false;
        for list in [&mut self.contacts, &mut self.sleeping_contacts] {
            list.retain(|c| c.a != slot && c.b != slot);
        }
    }

    pub fn get(&self, body: Handle<Body>) -> Option<&Body> {
        self.pool.get(body)
    }
    pub fn iter(&self) -> impl Iterator<Item = (Handle<Body>, &Body)> {
        self.pool.iter()
    }
    /// The placed shapes of one body. Empty for a stale handle.
    pub fn parts(&self, body: Handle<Body>) -> impl Iterator<Item = &Collider> {
        let parts = self.pool.get(body).map_or(&[][..], |b| &b.parts[..b.part_count as usize]);
        parts.iter().map(|&i| &self.colliders[i as usize])
    }
    /// The body behind `ObjectId::Moving`, from a query or an impact.
    pub fn handle(&self, object: ObjectId) -> Option<Handle<Body>> {
        match object {
            ObjectId::Moving(slot) => self.handles.get(slot as usize).copied().flatten(),
            _ => None,
        }
    }
    /// What queries report for this body. For `Filter::exclude`.
    pub fn object(body: Handle<Body>) -> ObjectId {
        ObjectId::Moving(body.slot() as u32)
    }
    /// All shapes of all bodies, for `Scene::moving`.
    pub fn colliders(&self) -> &[Collider] {
        &self.colliders
    }
    pub fn stats(&self) -> BodyStats {
        self.stats
    }

    /// Sets the velocity of a dynamic or kinematic body and wakes it.
    pub fn set_velocity(&mut self, body: Handle<Body>, velocity: Vec3, spin: Vec3) {
        let Some(b) = self.pool.get_mut(body) else { return };
        if b.motion == Motion::Static || !velocity.is_finite() || !spin.is_finite() {
            return;
        }
        let changed = b.velocity != velocity || b.spin != spin;
        (b.velocity, b.spin) = (velocity, spin);
        if changed {
            self.wake(body);
            self.wake_touching(body);
        }
    }

    /// Gives a kinematic body the velocity that brings it to `pose` in the next step. Call it every
    /// step for a door or a lift that follows an animation; pass the last pose to stop.
    pub fn move_kinematic(&mut self, body: Handle<Body>, pose: Pose) {
        let Some(b) = self.pool.get(body).filter(|b| b.motion == Motion::Kinematic) else { return };
        let rate = 1.0 / FixedStep::dt_seconds();
        let target = pose.position() + pose.rotation() * b.center;
        let turn = pose.rotation() * b.pose.rotation().conjugate();
        let turn = if turn.w < 0.0 { -turn } else { turn };
        let velocity = (target - b.center()) * rate;
        self.set_velocity(body, velocity, turn.to_scaled_axis() * rate);
    }

    /// Places a body somewhere else at once and wakes it and its old neighbours.
    pub fn teleport(&mut self, body: Handle<Body>, pose: Pose) {
        if !pose.position().is_finite() || !self.pool.contains(body) {
            return;
        }
        self.wake(body);
        self.wake_touching(body);
        let b = self.pool.get_mut(body).expect("checked above");
        (b.pose, b.last_pose) = (pose, pose);
        self.marks[body.slot()] = None;
        self.place(body);
    }

    /// Velocity that carried the body through the last step if only gravity and impulses given before the
    /// step acted on it. Gravity comes in slices during a step, so `Body::velocity` is ahead of this. A
    /// force that is given as one impulse per step must be computed from this one to hold still.
    pub fn mean_velocity(&self, body: Handle<Body>) -> Option<Vec3> {
        let ahead = (SUBSTEPS - 1) as f32 / (2 * SUBSTEPS) as f32 * FixedStep::dt_seconds();
        self.pool.get(body).map(|b| if b.asleep { Vec3::ZERO } else { b.velocity - self.gravity * ahead })
    }

    /// Moves everything by `delta`, for a world that shifts its origin. Speeds, sleep and contacts between
    /// bodies stay. The caller moves whatever else has world coordinates; a `StaticWorld` cannot move.
    pub fn shift(&mut self, delta: Vec3) {
        if !delta.is_finite() {
            return;
        }
        let by = |p: Pose| Pose::new(p.position() + delta, p.rotation());
        for b in self.pool.as_mut_slice() {
            (b.pose, b.last_pose) = (by(b.pose), by(b.last_pose));
        }
        for slot in 0..self.handles.len() {
            if let Some(h) = self.handles[slot] {
                self.place(h);
            }
        }
        for j in self.joints.as_mut_slice().iter_mut().filter(|j| j.b.is_none()) {
            j.row.anchor_b += delta;
        }
        let bodies = self.config.bodies;
        self.contacts.retain(|c| (c.b as usize) < bodies);
        self.sleeping_contacts.retain(|c| (c.b as usize) < bodies);
        self.ranges_hold = false;
        self.marks.fill(None);
    }

    /// Hits a dynamic body: `impulse` in newton seconds at a world point. Wakes it.
    pub fn apply_impulse(&mut self, body: Handle<Body>, impulse: Vec3, point: Vec3) {
        if !impulse.is_finite() || !point.is_finite() {
            return;
        }
        self.wake(body);
        let Some(b) = self.pool.get_mut(body) else { return };
        let turn = Mat3::from_quat(b.pose.rotation());
        b.velocity += impulse * b.inv_mass;
        b.spin += turn * (b.inv_inertia * (turn.transpose() * (point - b.center()).cross(impulse)));
    }

    pub(super) fn replace_shape(&mut self, body: Handle<Body>, shape: &Shape, place: Pose) {
        let Some(b) = self.pool.get(body) else { return };
        let (i, pose) = (b.parts[0] as usize, b.pose.then(place));
        self.places[i] = place;
        self.colliders[i].set_shape(shape.clone(), pose);
        self.clouds[i].fresh = false;
        self.marks[body.slot()] = None;
    }
    pub(crate) fn set_ignored(&mut self, body: Handle<Body>, ignored: Option<ObjectId>) {
        if let Some(b) = self.pool.get_mut(body) {
            b.ignores = if let Some(ObjectId::Moving(slot)) = ignored { slot } else { NONE };
        }
    }

    /// Moves the colliders to where the body is.
    fn place(&mut self, body: Handle<Body>) {
        let b = self.pool.get(body).expect("only called for live bodies");
        for &i in &b.parts[..b.part_count as usize] {
            let i = i as usize;
            self.colliders[i].set_pose(b.pose.then(self.places[i]));
            self.clouds[i].fresh = false;
        }
    }

    // ------------------------------------------------------------ joints

    /// Joins `a` to `b`, or to the world when `b` is `None`, in the poses they have now. For loading:
    /// a refusal allocates its message.
    pub fn join(
        &mut self,
        a: Handle<Body>,
        b: Option<Handle<Body>>,
        desc: JointDesc,
    ) -> Result<Handle<Joint>, AngineError> {
        let bad = |measured: &str, limit: &str| Err(AngineError::new(JOINT_INVALID, "Bodies::join", measured, limit));
        desc.check()?;
        if b == Some(a) || !self.pool.contains(a) || b.is_some_and(|b| !self.pool.contains(b)) {
            return bad("a removed body, or the same body twice", "two live bodies");
        }
        let movable = |h: Handle<Body>| self.pool.get(h).is_some_and(|b| b.motion == Motion::Dynamic);
        if !movable(a) && !b.is_some_and(movable) {
            return bad("no dynamic body", "at least one dynamic body");
        }
        let joint = Joint::new(a, self.pool.get(a), b, b.and_then(|b| self.pool.get(b)), desc);
        let Some(handle) = self.joints.spawn(joint) else {
            return bad(&format!("{} joints", self.config.joints), "BodiesConfig::joints");
        };
        for h in [Some(a), b].into_iter().flatten() {
            self.wake(h);
            self.pool.get_mut(h).expect("checked above").joints += 1;
        }
        Ok(handle)
    }

    pub fn remove_joint(&mut self, joint: Handle<Joint>) {
        let Some(j) = self.joints.despawn(joint) else { return };
        for h in [Some(j.a), j.b].into_iter().flatten() {
            self.wake(h);
            if let Some(b) = self.pool.get_mut(h) {
                b.joints -= 1;
            }
        }
    }

    /// Current angle of a hinge in radians, 0 where it was created. `None` for other joints.
    pub fn hinge_angle(&self, joint: Handle<Joint>) -> Option<f32> {
        let j = self.joints.get(joint)?;
        let turn =
            |h: Option<Handle<Body>>| h.and_then(|h| self.pool.get(h)).map_or(Quat::IDENTITY, |b| b.pose.rotation());
        j.angle(turn(Some(j.a)), turn(j.b))
    }

    /// Drives a hinge at `speed` (radians per second) with at most `torque` (newton metres). A torque
    /// of 0 switches the motor off and leaves the hinge friction.
    pub fn set_motor(&mut self, joint: Handle<Joint>, speed: f32, torque: f32) {
        let Some(j) = self.joints.get_mut(joint) else { return };
        if j.set_motor(speed, torque) {
            let (a, b) = (j.a, j.b);
            self.wake(a);
            if let Some(b) = b {
                self.wake(b);
            }
        }
    }

    // ---------------------------------------------------------- sleeping

    /// Wakes a body and everything that fell asleep with it.
    pub fn wake(&mut self, body: Handle<Body>) {
        let Some(b) = self.pool.get(body).filter(|b| b.asleep) else { return };
        let group = b.group;
        for b in self.pool.as_mut_slice() {
            if b.asleep && b.group == group {
                (b.asleep, b.still) = (false, WOKEN);
            }
        }
        let is_awake = |slot: u32| {
            let handle = self.handles.get(slot as usize).copied().flatten();
            handle.and_then(|h| self.pool.get(h)).is_some_and(|b| b.motion == Motion::Dynamic && !b.asleep)
        };
        let mut i = 0;
        while i < self.sleeping_contacts.len() {
            let c = &self.sleeping_contacts[i];
            if is_awake(c.a) || is_awake(c.b) {
                let c = self.sleeping_contacts.swap_remove(i);
                self.ranges_hold = false;
                if self.contacts.len() < self.config.contacts {
                    self.contacts.push(c);
                }
            } else {
                i += 1;
            }
        }
    }

    /// Wakes a body and restarts its countdown to sleep. For measurements that need it awake.
    pub fn set_awake(&mut self, body: Handle<Body>) {
        self.wake(body);
        if let Some(b) = self.pool.get_mut(body) {
            b.still = 0.0;
        }
    }

    /// Wakes every sleeping body that has a contact with this one, and this one itself.
    fn wake_touching(&mut self, body: Handle<Body>) {
        let slot = body.slot() as u32;
        // Waking moves contacts between the lists, so start again after each.
        loop {
            let near = self.sleeping_contacts.iter().chain(&self.contacts).filter(|c| c.a == slot || c.b == slot);
            let sides = near.flat_map(|c| [c.a, c.b]);
            let mut handles = sides.filter_map(|s| self.handles.get(s as usize).copied().flatten());
            let Some(sleeper) = handles.find(|h| self.pool.get(*h).is_some_and(|b| b.asleep)) else { return };
            self.wake(sleeper);
        }
    }

    // -------------------------------------------------------------- step

    /// Advances one 60 Hz step and adds the impacts to `impacts`. Never allocates.
    pub fn step(&mut self, world: &StaticWorld, impacts: &mut EventQueue<Impact>) {
        let dt = FixedStep::dt_seconds();
        if self.world != world.serial {
            // Another zone: whatever rested on the old one must look again.
            self.world = world.serial;
            self.marks.fill(None);
            for slot in 0..self.handles.len() {
                if let Some(h) = self.handles[slot] {
                    self.wake(h);
                }
            }
        }
        self.find_pairs(dt);
        self.find_steady();
        std::mem::swap(&mut self.contacts, &mut self.last_contacts);
        self.contacts.clear();
        self.table.fill(&self.last_contacts);
        self.make_contacts(world, dt);
        self.solve(dt);
        self.report(impacts);
        self.finish(world, dt);
        self.fall_asleep(dt);
        self.stats.awake = self.pool.as_slice().iter().filter(|b| b.motion == Motion::Dynamic && !b.asleep).count();
    }

    /// Collects the pairs of bodies whose bounds overlap, by sorting them along x. Wakes a sleeping
    /// body as soon as one in motion gets this close.
    fn find_pairs(&mut self, dt: f32) {
        loop {
            self.awake.clear();
            for (h, b) in self.pool.iter() {
                let mut bounds = Aabb::EMPTY;
                if b.is_moving() {
                    self.awake.push(h.slot() as u32);
                    let grow = Vec3::splat(MARGIN + (b.spin.length() * b.reach * dt).min(b.reach));
                    for &i in &b.parts[..b.part_count as usize] {
                        bounds = bounds.union(self.colliders[i as usize].aabb());
                    }
                    let ahead = b.velocity * dt;
                    bounds.min += ahead.min(Vec3::ZERO) - grow;
                    bounds.max += ahead.max(Vec3::ZERO) + grow;
                } else {
                    for &i in &b.parts[..b.part_count as usize] {
                        bounds = bounds.union(self.colliders[i as usize].aabb());
                    }
                }
                self.bounds[h.slot()] = bounds;
            }
            // Nearly sorted from the last step, so insertion sort is close to one pass.
            for i in 1..self.order.len() {
                let mut at = i;
                while at > 0
                    && self.bounds[self.order[at] as usize].min.x < self.bounds[self.order[at - 1] as usize].min.x
                {
                    self.order.swap(at, at - 1);
                    at -= 1;
                }
            }
            self.pairs.clear();
            let mut sleeper = None;
            for (i, &p) in self.order.iter().enumerate() {
                let bp = self.bounds[p as usize];
                for &q in &self.order[i + 1..] {
                    let bq = self.bounds[q as usize];
                    if bq.min.x > bp.max.x {
                        break;
                    }
                    if bq.min.y > bp.max.y || bp.min.y > bq.max.y || bq.min.z > bp.max.z || bp.min.z > bq.max.z {
                        continue;
                    }
                    let (a, b) = (p.min(q), p.max(q));
                    let (ba, bb) = (self.body(a), self.body(b));
                    let dynamic = |b: &Body| b.motion == Motion::Dynamic;
                    if !(ba.is_moving() || bb.is_moving()) || !(dynamic(ba) || dynamic(bb)) || !self.may_touch(a, b) {
                        continue;
                    }
                    // A nearly still neighbour leaves it asleep and rests on it as on a wall. Otherwise two
                    // quiet groups would keep waking each other.
                    let wakes = |b: &Body| b.is_moving() && b.point_speed() >= STILL_SPEED;
                    if (ba.asleep && wakes(bb)) || (bb.asleep && wakes(ba)) {
                        sleeper = self.handles[if ba.asleep { a } else { b } as usize];
                    }
                    if self.pairs.len() < self.pairs.capacity() {
                        self.pairs.push((a, b));
                    } else {
                        self.stats.dropped_contacts += 1;
                    }
                }
            }
            match sleeper {
                Some(s) => self.wake(s),
                None => return,
            }
        }
    }

    /// Decides which bodies may keep their contacts, and remembers where the others are now.
    fn find_steady(&mut self) {
        for (h, b) in self.pool.iter() {
            let (center, rotation) = (b.center(), b.pose.rotation());
            let steady = self.marks[h.slot()].is_some_and(|(c, q)| {
                let turned = 2.0 * (q.conjugate() * rotation).xyz().length();
                center.distance(c) + turned * b.reach < STEADY_DRIFT
            });
            self.steady[h.slot()] = steady;
            if !steady {
                self.marks[h.slot()] = Some((center, rotation));
            }
        }
    }

    /// Brings a kept contact up to date with where its bodies are now.
    fn refresh(&self, c: &mut Contact) {
        let frame = |s: u32| match s as usize == self.config.bodies {
            true => (Vec3::ZERO, Quat::IDENTITY),
            false => (self.body(s).center(), self.body(s).pose.rotation()),
        };
        let ((ca, qa), (cb, qb)) = (frame(c.a), frame(c.b));
        for (p, (la, lb)) in c.points.iter_mut().zip(c.anchors).take(c.count as usize) {
            let (ra, rb) = (qa * la, qb * lb + (cb - ca));
            p.gap = (ra - rb).dot(c.normal);
            p.at = (ra + rb) * 0.5;
        }
    }

    fn make_clouds(&mut self, collider: u32) {
        let i = collider as usize;
        if !self.clouds[i].fresh {
            self.clouds[i] = Clouds::new(&self.colliders[i]);
        }
    }

    fn body(&self, slot: u32) -> &Body {
        self.handles[slot as usize].and_then(|h| self.pool.get(h)).expect("slot is live")
    }

    fn may_touch(&self, a: u32, b: u32) -> bool {
        let (ba, bb) = (self.body(a), self.body(b));
        let accepted = ba.collides_with.intersects(bb.layers) && bb.collides_with.intersects(ba.layers);
        let ignored = ba.ignores == b || bb.ignores == a;
        let joined = || {
            let is = |h: Handle<Body>, s: u32| h.slot() as u32 == s;
            self.joints
                .as_slice()
                .iter()
                .any(|j| j.b.is_some_and(|jb| (is(j.a, a) && is(jb, b)) || (is(j.a, b) && is(jb, a))))
        };
        accepted && !ignored && !(ba.joints > 0 && bb.joints > 0 && joined())
    }

    fn material(&self, s: SurfaceId) -> Material {
        self.materials.get(usize::from(s.0)).copied().unwrap_or(Material::DEFAULT)
    }

    fn make_contacts(&mut self, world: &StaticWorld, dt: f32) {
        let world_slot = self.config.bodies as u32;
        for i in 0..self.pairs.len() {
            let (a, b) = self.pairs[i];
            let (ba, bb) = (self.body(a), self.body(b));
            let origin = ba.center();
            let (velocity, turning) =
                (ba.velocity - bb.velocity, ba.spin.length() * ba.reach + bb.spin.length() * bb.reach);
            let (parts_a, parts_b) = (ba.parts, bb.parts);
            let (count_a, count_b) = (ba.part_count as usize, bb.part_count as usize);
            let steady = self.steady[a as usize] && self.steady[b as usize];
            for (pa, &ia) in parts_a[..count_a].iter().enumerate() {
                for (pb, &ib) in parts_b[..count_b].iter().enumerate() {
                    let key = (a * 4 + pa as u32, b * 4 + pb as u32);
                    let last = self.table.find_any(&self.last_contacts, key);
                    if let Some(mut c) = last.copied().filter(|_| steady) {
                        self.refresh(&mut c);
                        self.push(c);
                        continue;
                    }
                    let mut warm = last.map_or(Warm::default(), |c| c.warm);
                    self.make_clouds(ia);
                    self.make_clouds(ib);
                    let (ca, cb) = (&self.colliders[ia as usize], &self.colliders[ib as usize]);
                    let (sa, sb) = (self.clouds[ia as usize].solid(ca), self.clouds[ib as usize].solid(cb));
                    let points = touch(&sa, &sb, &mut warm, origin, velocity * dt, turning * dt);
                    let (object, surfaces) = (ObjectId::Moving(b), [ca.surface, cb.surface]);
                    self.keep(Contact { warm, ..Contact::new(key, a, b, object, surfaces) }, points);
                }
            }
        }
        for i in 0..self.awake.len() {
            let a = self.awake[i];
            let ba = self.body(a);
            if ba.motion != Motion::Dynamic {
                continue;
            }
            let first = self.contacts.len() as u32;
            if self.steady[a as usize] && self.ranges_hold {
                let (start, count) = self.world_contacts[a as usize];
                for j in start..start + count {
                    let mut c = self.last_contacts[j as usize];
                    self.refresh(&mut c);
                    self.push(c);
                }
                self.world_contacts[a as usize] = (first, self.contacts.len() as u32 - first);
                continue;
            }
            let ba = self.body(a);
            let (origin, velocity, turning) = (ba.center(), ba.velocity, ba.spin.length() * ba.reach);
            let ahead = |n: Vec3| reach_ahead(velocity, turning, n, dt);
            let (parts, count, mask) = (ba.parts, ba.part_count as usize, ba.collides_with);
            let grow = MARGIN + (turning * dt).min(ba.reach);
            for (part, &ia) in parts[..count].iter().enumerate() {
                self.make_clouds(ia);
                let key = a * 4 + part as u32;
                let box_ = self.colliders[ia as usize].aabb();
                let (min, max) =
                    (box_.min + (velocity * dt).min(Vec3::ZERO), box_.max + (velocity * dt).max(Vec3::ZERO));
                let near = Aabb { min: min - grow, max: max + grow };
                let mut mesh = Mesh::default();
                let path = MovingBox::new(near.center(), near.half(), Vec3::ZERO);
                let scene = Scene { world, moving: &[] };
                let surface = self.colliders[ia as usize].surface;
                // The visitor borrows `self`, so solid contacts wait here until it is done.
                let mut found: [Option<(Contact, Points)>; MAX_SOLIDS] = [None; MAX_SOLIDS];
                let mut found_count = 0;
                let mut lost = 0;
                scene.visit(path, 0.0, Filter::from(mask), |target, object, other, limit| {
                    let c = &self.colliders[ia as usize];
                    let sa = self.clouds[ia as usize].solid(c);
                    match target {
                        Target::Triangle(t, edges) => {
                            let around = Aabb::around(t);
                            if around.min.cmple(near.max).all() && around.max.cmpge(near.min).all() {
                                mesh.touch(&sa, t, edges, origin, &ahead, object, other);
                            }
                        }
                        Target::Solid(solid) => {
                            let ObjectId::Solid(id) = object else { return limit };
                            let key = (key, SOLID | id);
                            let last = self.table.find_any(&self.last_contacts, key);
                            let mut warm = last.map_or(Warm::default(), |c| c.warm);
                            let clouds = Clouds::new(solid);
                            let points =
                                touch(&sa, &clouds.solid(solid), &mut warm, origin, velocity * dt, turning * dt);
                            if found_count < MAX_SOLIDS {
                                let contact = Contact::new(key, a, world_slot, object, [surface, other]);
                                found[found_count] = Some((Contact { warm, ..contact }, points));
                                found_count += 1;
                            } else {
                                lost += 1;
                            }
                        }
                    }
                    limit
                });
                self.stats.dropped_contacts += lost + mesh.lost;
                for (contact, points) in found.into_iter().flatten() {
                    self.keep(contact, points);
                }
                for patch in mesh.patches.into_iter().flatten() {
                    let contact = Contact::new((key, MESH), a, world_slot, patch.object, [surface, patch.surface]);
                    self.keep(contact, patch.points);
                }
            }
            self.world_contacts[a as usize] = (first, self.contacts.len() as u32 - first);
        }
        self.ranges_hold = true;
        self.stats.contacts = self.contacts.iter().filter(|c| c.count > 0).count();
    }

    /// Stores a contact and hands it the impulses its points had in the last step.
    fn keep(&mut self, mut contact: Contact, mut points: Points) {
        points.reduce();
        let list = points.as_slice();
        contact.normal = points.normal;
        contact.count = list.len() as u32;
        contact.points[..list.len()].copy_from_slice(list);
        let ba = self.body(contact.a);
        let (qa, apart, qb) = match contact.b as usize == self.config.bodies {
            true => (ba.pose.rotation(), ba.center(), Quat::IDENTITY),
            false => {
                let bb = self.body(contact.b);
                (ba.pose.rotation(), ba.center() - bb.center(), bb.pose.rotation())
            }
        };
        for (anchor, p) in contact.anchors.iter_mut().zip(list) {
            let half = points.normal * (0.5 * p.gap);
            *anchor = (qa.conjugate() * (p.at + half), qb.conjugate() * (p.at - half + apart));
        }
        if let Some(last) = self.table.find(&self.last_contacts, contact.key, points.normal) {
            contact.impulses.friction = last.impulses.friction;
            contact.impulses.twist = last.impulses.twist;
            // By id, and else by place: where two edges lie on each other, rounding decides from step
            // to step whether a point is a corner or a crossing.
            let old = &last.points[..last.count as usize];
            let mut used = [false; 4];
            let mut found = [None; 4];
            for (f, p) in found.iter_mut().zip(list) {
                *f = old.iter().position(|q| q.id == p.id);
                if let Some(j) = *f {
                    used[j] = true;
                }
            }
            for (f, p) in found.iter_mut().zip(list).filter(|f| f.0.is_none()) {
                let near = |j: &usize| !used[*j] && old[*j].at.distance_squared(p.at) < MARGIN * MARGIN;
                *f = (0..old.len()).find(near);
                if let Some(j) = *f {
                    used[j] = true;
                }
            }
            for (impulse, f) in contact.impulses.normal.iter_mut().zip(found) {
                *impulse = f.map_or(0.0, |j| last.impulses.normal[j]);
            }
        }
        self.push(contact);
    }

    fn push(&mut self, contact: Contact) {
        if self.contacts.len() < self.config.contacts {
            self.contacts.push(contact);
        } else {
            self.stats.dropped_contacts += 1;
        }
    }

    fn solve(&mut self, dt: f32) {
        let h = solver::substep_seconds();
        for (handle, b) in self.pool.iter() {
            let turn = Mat3::from_quat(b.pose.rotation());
            let dynamic = b.motion == Motion::Dynamic;
            self.speeds[handle.slot()] = Speed { v: b.velocity.into(), w: b.spin.into() };
            self.drifts[handle.slot()] = Drift::default();
            self.movers[handle.slot()] = Mover {
                rotation: b.pose.rotation(),
                inv_mass: if b.asleep { 0.0 } else { b.inv_mass },
                inv_inertia: if b.asleep { Mat3A::ZERO } else { Mat3A::from(turn * b.inv_inertia * turn.transpose()) },
                fall: if dynamic { Vec3A::from(self.gravity * h) } else { Vec3A::ZERO },
                keep: b.keep_spin,
            };
        }
        let mut rows = std::mem::take(&mut self.rows);
        rows.clear();
        // Contacts with the static world come last in each pass: they are the ones that must hold.
        for with_world in [false, true] {
            for (i, c) in self.contacts.iter().enumerate() {
                if c.count == 0 || (c.b as usize == self.config.bodies) != with_world {
                    continue;
                }
                let center = |s: u32| if s as usize == self.config.bodies { Vec3::ZERO } else { self.body(s).center() };
                let apart = center(c.a) - center(c.b);
                let mut points = [(Vec3::ZERO, Vec3::ZERO, 0.0); 4];
                for (p, q) in points.iter_mut().zip(&c.points[..c.count as usize]) {
                    *p = (q.at, q.at + apart, q.gap);
                }
                let (ma, mb) = (self.material(c.surfaces[0]), self.material(c.surfaces[1]));
                rows.push(Row::new(
                    &self.movers,
                    &self.speeds,
                    &Setup {
                        a: c.a,
                        b: c.b,
                        contact: i as u32,
                        normal: c.normal,
                        points: &points[..c.count as usize],
                        friction: (ma.friction * mb.friction).sqrt(),
                        bounce: ma.bounce.max(mb.bounce),
                        impulses: c.impulses,
                    },
                ));
            }
        }
        let world_slot = self.config.bodies as u32;
        for j in self.joints.as_mut_slice() {
            let a = self.pool.get(j.a).expect("joints go with their bodies");
            let b = j.b.and_then(|b| self.pool.get(b));
            j.prepare(a, b, world_slot);
        }

        let (movers, speeds, drifts) = (&mut self.movers, &mut self.speeds, &mut self.drifts);
        let live = |j: &Joint, pool: &Pool<Body>| {
            [Some(j.a), j.b].into_iter().flatten().any(|h| pool.get(h).is_some_and(|b| b.inv_mass > 0.0 && !b.asleep))
        };
        for _ in 0..SUBSTEPS {
            solver::integrate_velocities(movers, speeds, &self.awake);
            for j in self.joints.as_slice().iter().filter(|j| live(j, &self.pool)) {
                j.row.warm_start(movers, speeds);
            }
            for r in &mut rows {
                r.warm_start(speeds);
            }
            for pull in [true, false] {
                for j in self.joints.as_mut_slice().iter_mut().filter(|j| live(j, &self.pool)) {
                    j.row.solve(movers, speeds, drifts, h, pull);
                }
                for r in &mut rows {
                    r.solve(speeds, drifts, SUBSTEPS as f32 / dt, pull);
                }
                if pull {
                    solver::integrate_positions(movers, speeds, drifts, &self.awake, h);
                }
            }
        }
        for r in &mut rows {
            r.bounce(speeds);
        }
        for r in &rows {
            let c = &mut self.contacts[r.contact as usize];
            c.impulses = r.impulses();
            c.touching = r.result().0 > 0.0;
        }
        self.rows = rows;
    }

    fn report(&self, impacts: &mut EventQueue<Impact>) {
        for r in &self.rows {
            let (impulse, speed) = r.result();
            if impulse == 0.0 || speed < self.config.impact_speed {
                continue;
            }
            let c = &self.contacts[r.contact as usize];
            let at = c.points[..c.count as usize].iter().map(|p| p.at).sum::<Vec3>() / c.count as f32;
            impacts.push(Impact {
                body: self.handles[c.a as usize].expect("contacts have live bodies"),
                other: c.object,
                impulse,
                speed,
                point: self.body(c.a).center() + at,
                normal: c.normal,
                surface: c.surfaces[0],
                other_surface: c.surfaces[1],
            });
        }
    }

    /// Takes the results over into the bodies and moves their colliders.
    fn finish(&mut self, world: &StaticWorld, dt: f32) {
        for b in self.pool.as_mut_slice() {
            b.last_pose = b.pose;
        }
        for i in 0..self.awake.len() {
            let handle = self.handles[self.awake[i] as usize].expect("awake bodies are live");
            let (m, speed, drift) =
                (self.movers[handle.slot()], self.speeds[handle.slot()], self.drifts[handle.slot()]);
            let b = self.pool.get(handle).expect("awake bodies are live");
            let from = b.center();
            let mut center = from + Vec3::from(drift.moved);
            if b.fast && b.motion == Motion::Dynamic {
                center = self.stop_at_wall(world, handle, b, m.rotation, center);
            }
            let b = self.pool.get_mut(handle).expect("awake bodies are live");
            b.pose = Pose::new(center - m.rotation * b.center, m.rotation);
            if b.motion == Motion::Dynamic {
                (b.velocity, b.spin) = (speed.v.into(), speed.w.into());
                // The solver used the inertia of the old rotation. Where the new one makes the same
                // spin worth more energy, take the difference out.
                let energy = |q: Quat| {
                    let spin = q.conjugate() * b.spin;
                    spin.dot(b.inertia * spin)
                };
                let (old, new) = (energy(b.last_pose.rotation()), energy(m.rotation));
                if new > old {
                    b.spin *= (old / new).sqrt();
                }
                // An impulse that holds a body against gravity (a car on its springs) leaves speed at the
                // end of a step in which it went nowhere, so the way it moved counts as well.
                let moved = Vec3::from(drift.moved).length() / dt + b.spin.length() * b.reach;
                b.still = if b.point_speed().min(moved) < STILL_SPEED { b.still + dt } else { 0.0 };
            }
            self.place(handle);
        }
    }

    /// Tunnelling check: sweeps a ball inside each shape along the way of this step. Returns where
    /// the mass centre may go. The rest of the overlap is solved as a contact in the next step.
    fn stop_at_wall(&self, world: &StaticWorld, handle: Handle<Body>, b: &Body, turned: Quat, mut to: Vec3) -> Vec3 {
        let slot = handle.slot() as u32;
        for &part in &b.parts[..b.part_count as usize] {
            let (shape, place) = (self.colliders[part as usize].shape(), self.places[part as usize]);
            let radius = 0.75 * shape.inner_radius();
            let middle = place.position() + place.rotation() * shape.unit_mass().center;
            let start = b.pose.position() + b.pose.rotation() * middle;
            let way = to + turned * (middle - b.center) - start;
            let length = way.length();
            if length < 0.5 * radius {
                continue;
            }
            // Not `Shape::sphere`: it refuses a ball this small inside the smallest shapes.
            let (ball, start) = (Shape(Kind::Sphere { radius }), Pose::at(start));
            let hit = Scene { world, moving: &[] }.sweep_free(&ball, start, way, length, b.collides_with.into());
            let mut free = hit.map_or(length, |h| h.distance);
            let path = MovingBox::new(start.position(), Vec3::splat(radius), way / length);
            for c in &self.colliders {
                // The same rule as for contacts: masks of both sides, joints and ignored bodies.
                if c.id != slot && path.enter(free, &c.aabb()).is_some() && self.may_touch(slot, c.id) {
                    free = sweep_free_one(&ball, start, way, free, c).unwrap_or(free);
                }
            }
            if free < length {
                to -= way * (1.0 - free / length);
            }
        }
        to
    }

    /// Puts groups of touching bodies to sleep when none of them has moved for a while.
    fn fall_asleep(&mut self, dt: f32) {
        for (h, b) in self.pool.iter() {
            self.parent[h.slot()] = h.slot() as u32;
            self.still[h.slot()] = b.still;
        }
        fn root(parent: &mut [u32], mut i: u32) -> u32 {
            while parent[i as usize] != i {
                parent[i as usize] = parent[parent[i as usize] as usize];
                i = parent[i as usize];
            }
            i
        }
        let touching = self.contacts.iter().filter(|c| c.touching && (c.b as usize) < self.config.bodies);
        let joined = self.joints.as_slice().iter().filter_map(|j| Some((j.a.slot() as u32, j.b?.slot() as u32)));
        for (a, b) in touching.map(|c| (c.a, c.b)).chain(joined) {
            let (ba, bb) = (self.body(a), self.body(b));
            match (ba.motion, bb.motion) {
                (Motion::Dynamic, Motion::Dynamic) => {
                    let (a, b) = (root(&mut self.parent, a), root(&mut self.parent, b));
                    let still = self.still[a as usize].min(self.still[b as usize]);
                    self.parent[a.max(b) as usize] = a.min(b);
                    self.still[a.min(b) as usize] = still;
                }
                // Something carried or pushed by a moving platform stays awake.
                (Motion::Dynamic, _) if bb.is_moving() => {
                    let r = root(&mut self.parent, a);
                    self.still[r as usize] = 0.0;
                }
                (_, Motion::Dynamic) if ba.is_moving() => {
                    let r = root(&mut self.parent, b);
                    self.still[r as usize] = 0.0;
                }
                _ => {}
            }
        }
        let mut any = false;
        let first_group = self.groups;
        for &slot in &self.awake {
            let r = root(&mut self.parent, slot);
            let handle = self.handles[slot as usize].expect("awake bodies are live");
            let b = self.pool.get_mut(handle).expect("awake bodies are live");
            if b.motion == Motion::Dynamic && self.still[r as usize] >= STILL_SECONDS - 0.5 * dt {
                (b.asleep, b.velocity, b.spin) = (true, Vec3::ZERO, Vec3::ZERO);
                b.last_pose = b.pose;
                // Unique as long as a group number is not used again within capacity groups.
                b.group = first_group.wrapping_add(1 + r);
                any = true;
            }
        }
        if !any {
            return;
        }
        self.groups = first_group.wrapping_add(1 + self.config.bodies as u32);
        let mut i = 0;
        while i < self.contacts.len() {
            let c = &self.contacts[i];
            let moves = |s: u32| (s as usize) < self.config.bodies && self.body(s).is_moving();
            if !moves(c.a) && !moves(c.b) {
                let c = self.contacts.swap_remove(i);
                self.ranges_hold = false;
                if self.sleeping_contacts.len() < self.config.contacts {
                    self.sleeping_contacts.push(c);
                }
            } else {
                i += 1;
            }
        }
    }
}

/// Static solids that one shape can touch at once.
const MAX_SOLIDS: usize = 8;

impl Contact {
    fn new(key: (u32, u32), a: u32, b: u32, object: ObjectId, surfaces: [SurfaceId; 2]) -> Self {
        Self {
            key,
            a,
            b,
            normal: Vec3::Y,
            points: [Point::default(); 4],
            anchors: [(Vec3::ZERO, Vec3::ZERO); 4],
            count: 0,
            impulses: Impulses::default(),
            warm: Warm::default(),
            touching: false,
            object,
            surfaces,
        }
    }
}

/// How far ahead contacts are made: the margin plus what the pair can close in this step.
fn reach_ahead(velocity: Vec3, turning: f32, normal: Vec3, dt: f32) -> f32 {
    MARGIN + ((-velocity.dot(normal)).max(0.0) + turning) * dt
}

/// `path` is how far `a` moves relative to `b` in this step, `turn` how far their surfaces turn.
fn touch(a: &Solid, b: &Solid, warm: &mut Warm, origin: Vec3, path: Vec3, turn: f32) -> Points {
    let (va, vb) = (a.core.view(), b.core.view());
    let (normal, on_b, _) = narrow::separate(va, vb, warm);
    let n = normal.as_vec3();
    let mut out = Points::new(n);
    collide(&a.side(-n), &b.side(n), Some(on_b), origin.as_dvec3(), reach_ahead(path, turn, n, 1.0), &mut out);
    // A contact is an endless plane. Close past the corner of a shape, a fast body would hit the plane
    // where it only passes the shape, so contacts it does not reach are left out.
    let far = !out.as_slice().is_empty() && out.as_slice().iter().all(|p| p.gap > MARGIN + turn);
    let (dir, length) = path.as_dvec3().normalize_and_length();
    if far && narrow::sweep(va, vb, dir, length + f64::from(MARGIN), true).is_none() {
        return Points::new(n);
    }
    out
}

/// Contact points on neighbouring triangles that push the same way.
#[derive(Clone, Copy)]
struct Patch {
    points: Points,
    object: ObjectId,
    surface: SurfaceId,
    deepest: f32,
}

#[derive(Default)]
struct Mesh {
    patches: [Option<Patch>; 6],
    lost: u64,
}

impl Mesh {
    #[allow(clippy::too_many_arguments)]
    fn touch(
        &mut self,
        a: &Solid,
        t: &[Vec3; 3],
        edges: u8,
        origin: Vec3,
        ahead: &impl Fn(Vec3) -> f32,
        object: ObjectId,
        surface: SurfaceId,
    ) {
        let t: [DVec3; 3] = t.map(|p| p.as_dvec3());
        let origin = origin.as_dvec3();
        let mut warm = Warm::default();
        let (normal, on_edge) = triangle_normal(a.core.view(), origin, &t, edges, &mut warm);
        let n = normal.as_vec3();
        let up = (t[1] - t[0]).cross(t[2] - t[0]).normalize().as_vec3();
        let front = up.dot((origin - t[0]).as_vec3()) >= 0.0;
        let side = Side {
            full: Convex { points: &t, radius: 0.0 },
            normal: if front { up } else { -up },
            corners: if front { &[0, 1, 2] } else { &[0, 2, 1] },
        };
        let mut points = Points::new(n);
        collide(&a.side(-n), &side, on_edge, origin, ahead(n), &mut points);
        let Some(deepest) = points.as_slice().iter().map(|p| p.gap).reduce(f32::min) else { return };
        let fits = |p: &Option<Patch>| p.as_ref().is_none_or(|p| p.points.normal.dot(n) > 0.999);
        let Some(slot) = self.patches.iter_mut().find(|p| fits(p)) else {
            self.lost += 1;
            return;
        };
        let patch = slot.get_or_insert(Patch { points: Points::new(n), object, surface, deepest });
        if deepest < patch.deepest {
            (patch.object, patch.surface, patch.deepest) = (object, surface, deepest);
        }
        let ObjectId::Triangle(index) = object else { return };
        for p in points.as_slice() {
            // A corner of the body keeps its id over all triangles; a cut edge belongs to one.
            let id = if p.id < 64 { p.id } else { p.id ^ index.wrapping_mul(0x9E37_79B1) | 64 };
            patch.points.add(Point { id, ..*p });
        }
    }
}

#[cfg(test)]
impl Bodies {
    /// Total kinetic energy plus height energy of the dynamic bodies, joules.
    pub(super) fn energy(&self) -> f64 {
        let one = |b: &Body| {
            let spin = b.pose.rotation().conjugate() * b.spin;
            let turning = 0.5 * spin.dot(b.inertia * spin);
            let moving = 0.5 * b.mass * b.velocity.length_squared();
            f64::from(moving + turning) - f64::from(b.mass) * self.gravity.as_dvec3().dot(b.center().as_dvec3())
        };
        self.pool.as_slice().iter().filter(|b| b.motion == Motion::Dynamic).map(one).sum()
    }
}
