//! Between-step state. Rebuild the scratch arrays and collision acceleration data locally.
use super::super::solver::JointKind;
use super::*;
use crate::core::error::SAVED_STATE_INVALID;
use crate::core::pool::{PoolSave, refill};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, Deserialize)]
enum Geometry {
    Sphere(f32),
    Capsule(f32, f32),
    Box(Vec3),
    Hull(Arc<[Vec3]>),
}
impl Geometry {
    fn capture(s: &Shape) -> Self {
        match &s.0 {
            Kind::Sphere { radius } => Self::Sphere(*radius),
            Kind::Capsule { radius, half } => Self::Capsule(*radius, *half),
            Kind::Box { half } => Self::Box(*half),
            Kind::Hull(h) => Self::Hull(h.points.clone()),
        }
    }
    fn build(&self) -> Option<Shape> {
        match *self {
            Self::Sphere(r) => Shape::sphere(r).ok(),
            Self::Capsule(radius, half) => {
                Shape::sphere(radius).ok()?;
                (half.is_finite() && half >= 0.).then_some(Shape(Kind::Capsule { radius, half }))
            }
            Self::Box(h) => Shape::cuboid(h).ok(),
            Self::Hull(ref points) => Shape::hull(points).ok(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BodiesSave {
    config: BodiesConfig,
    gravity: Vec3,
    world: u64,
    bodies: PoolSave<Body>,
    joints: PoolSave<Joint>,
    materials: Vec<Material>,
    stats: BodyStats,
    spawned: u64,
    groups: u32,
    parts: Vec<(Geometry, Pose, SurfaceId)>,
    order: Vec<u32>,
    marks: Vec<Option<(Vec3, Quat)>>,
    ranges: Option<Vec<(u32, u32)>>,
    /// The memory of `ranges` while that is `None`.
    #[serde(skip)]
    no_ranges: Vec<(u32, u32)>,
    contacts: Vec<Contact>,
    sleeping: Vec<Contact>,
}
fn invalid(field: &str) -> EngineError {
    EngineError::new(SAVED_STATE_INVALID, "Bodies", field, "valid state from the same level and configuration")
}
fn pose(p: Pose) -> bool {
    p.position().is_finite() && p.rotation().is_normalized()
}

impl Bodies {
    pub(in crate::physics) fn matches_character(&self, h: Handle<Body>, shape: &Shape, position: Vec3) -> bool {
        self.get(h).is_some_and(|b| {
            b.motion == Motion::Kinematic
                && b.pose.position() == position
                && b.part_count == 1
                && self.colliders[b.parts[0] as usize].shape() == shape
        })
    }
    pub fn save(&self) -> BodiesSave {
        self.save_over(None)
    }

    /// `save` in the memory of an older one.
    pub(crate) fn save_over(&self, old: Option<BodiesSave>) -> BodiesSave {
        let (pools, lists, (parts, order, marks, contacts, sleeping)) = old
            .map(|o| {
                let ranges = o.ranges.unwrap_or(o.no_ranges);
                ((o.bodies, o.joints), (o.materials, ranges), (o.parts, o.order, o.marks, o.contacts, o.sleeping))
            })
            .unwrap_or_default();
        let parts_now = self.colliders.iter().zip(&self.places);
        let ranges = refill(lists.1, self.world_contacts.len(), self.world_contacts.iter().copied());
        let (ranges, no_ranges) = if self.ranges_hold { (Some(ranges), Vec::new()) } else { (None, ranges) };
        let copy = |to, from: &Vec<Contact>| refill(to, self.config.contacts, from.iter().cloned());
        BodiesSave {
            config: self.config,
            gravity: self.gravity,
            world: self.world,
            bodies: self.pool.snapshot(pools.0),
            joints: self.joints.snapshot(pools.1),
            materials: refill(lists.0, 0, self.materials.iter().cloned()),
            stats: self.stats,
            spawned: self.spawned,
            groups: self.groups,
            parts: refill(
                parts,
                self.colliders.capacity(),
                parts_now.map(|(c, p)| (Geometry::capture(c.shape()), *p, c.surface)),
            ),
            order: refill(order, self.order.capacity(), self.order.iter().copied()),
            marks: refill(marks, 0, self.marks.iter().copied()),
            ranges,
            no_ranges,
            contacts: copy(contacts, &self.contacts),
            sleeping: copy(sleeping, &self.sleeping_contacts),
        }
    }

    /// Replace only after all checks pass. Handles belong to the saved timeline.
    pub fn restore(&mut self, s: &BodiesSave, world: &StaticWorld) -> Result<(), EngineError> {
        if s.config != self.config
            || !s.gravity.is_finite()
            || !s.config.gravity.is_finite()
            || !s.config.impact_speed.is_finite()
        {
            return Err(invalid("config, gravity"));
        }
        if s.world != world.serial
            && (s.world != 0
                || s.ranges.is_some()
                || !s.contacts.is_empty()
                || !s.sleeping.is_empty()
                || s.marks.iter().any(Option::is_some))
        {
            return Err(invalid("world"));
        }
        let n = self.config.bodies;
        let cap = self.config.contacts;
        if s.parts.len() > MAX_PARTS * n
            || s.order.len() > n
            || s.marks.len() != n
            || s.contacts.len() > cap
            || s.sleeping.len() > cap
            || s.ranges.as_ref().is_some_and(|r| r.len() != n)
        {
            return Err(invalid("parts, order, marks, contacts, sleeping, ranges"));
        }
        if s.materials.len() > 65536
            || !s.materials.iter().all(|m| m.friction.is_finite() && m.friction >= 0. && (0.0..=1.).contains(&m.bounce))
        {
            return Err(invalid("materials"));
        }
        if s.spawned > i64::MAX as u64
            || s.stats.awake > n
            || s.stats.contacts > cap
            || [s.stats.rejected, s.stats.recycled, s.stats.dropped_contacts].iter().any(|&x| x > i64::MAX as u64)
        {
            return Err(invalid("spawned, stats"));
        }
        let mut x = Self::new(self.config);
        x.pool.rebuild(&s.bodies).ok_or_else(|| invalid("bodies slots"))?;
        if x.pool.spawn_count() != s.spawned {
            return Err(invalid("spawned, generations"));
        }
        x.joints.rebuild(&s.joints).ok_or_else(|| invalid("joints slots"))?;
        let mut owners = vec![None; s.parts.len()];
        for (h, b) in x.pool.iter() {
            x.handles[h.slot()] = Some(h);
            if !(1..=MAX_PARTS).contains(&(b.part_count as usize))
                || !pose(b.pose)
                || !pose(b.last_pose)
                || !b.velocity.is_finite()
                || !b.spin.is_finite()
                || !b.center.is_finite()
                || !b.mass.is_finite()
                || !b.inv_mass.is_finite()
                || !b.inertia.is_finite()
                || !b.inv_inertia.is_finite()
                || !(0.0..=1.).contains(&b.keep_spin)
                || !b.reach.is_finite()
                || b.reach <= 0.
                || !b.still.is_finite()
                || b.still < 0.
                || b.born >= s.spawned
                || (b.ignores != NONE && b.ignores as usize >= n)
                || (if b.motion == Motion::Dynamic {
                    b.mass <= 0. || b.inv_mass != 1. / b.mass
                } else {
                    b.asleep || b.mass != 0. || b.inv_mass != 0.
                })
            {
                return Err(invalid(&format!("body[{}] pose, motion, mass, parts or sleep", h.slot())));
            }
            if b.parts[b.part_count as usize..].iter().any(|&p| p != NONE)
                || (b.asleep && (b.velocity != Vec3::ZERO || b.spin != Vec3::ZERO))
                || (b.motion != Motion::Dynamic && (b.inertia != Mat3::ZERO || b.inv_inertia != Mat3::ZERO))
                || (b.motion == Motion::Dynamic
                    && (b.inertia.inverse() != b.inv_inertia || b.inertia.determinant() <= 0.))
            {
                return Err(invalid("body.parts, sleeping velocity, inertia"));
            }
            for &i in &b.parts[..b.part_count as usize] {
                if owners.get_mut(i as usize).is_none_or(|o| o.replace(h).is_some()) {
                    return Err(invalid("body.parts"));
                }
            }
        }
        for ((g, p, surface), owner) in s.parts.iter().zip(owners) {
            let h = owner.ok_or_else(|| invalid("parts.owner"))?;
            let b = x.pool.get(h).ok_or_else(|| invalid("parts.owner"))?;
            let mut c =
                Collider::new(h.slot() as u32, g.build().ok_or_else(|| invalid("parts.shape"))?, b.pose.then(*p));
            if !pose(*p) || !pose(c.pose()) || !c.aabb().min.is_finite() || !c.aabb().max.is_finite() {
                return Err(invalid("parts.pose"));
            }
            c.layers = b.layers;
            c.surface = *surface;
            x.clouds.push(Clouds::new(&c));
            x.colliders.push(c);
            x.places.push(*p);
        }
        let mut seen = vec![false; n];
        for &i in &s.order {
            if x.handles.get(i as usize).is_none_or(Option::is_none) || std::mem::replace(&mut seen[i as usize], true) {
                return Err(invalid("order"));
            }
        }
        if s.order.len() != x.pool.len() || s.marks.iter().flatten().any(|(p, q)| !p.is_finite() || !q.is_normalized())
        {
            return Err(invalid("order, marks"));
        }
        x.check_joints()?;
        // Once for all contacts: a level has up to 100000 triangles.
        let triangles: HashSet<u32> = world.triangles.iter().map(|t| t.1).collect();
        for c in s.contacts.iter().chain(&s.sleeping) {
            x.check_contact(c, world, &triangles)?;
        }
        if let Some(ranges) = &s.ranges {
            // Waking a sleeper with cached contacts invalidates all ranges. A sleeper
            // without any contacts can wake without that invalidation.
            let mut wakes_with_contacts = vec![false; n];
            for c in &s.sleeping {
                wakes_with_contacts[c.a as usize] = true;
                if (c.b as usize) < n {
                    wakes_with_contacts[c.b as usize] = true;
                }
            }
            for (i, &(start, count)) in ranges.iter().enumerate() {
                if start as usize > cap || count as usize > cap {
                    return Err(invalid("ranges"));
                }
                if s.marks[i].is_some()
                    && x.handles[i].is_some_and(|h| {
                        x.get(h).is_some_and(|b| b.motion == Motion::Dynamic && (!b.asleep || !wakes_with_contacts[i]))
                    })
                {
                    let slice = s
                        .contacts
                        .get(start as usize..start as usize + count as usize)
                        .ok_or_else(|| invalid("ranges"))?;
                    if slice.iter().any(|c| c.a as usize != i || c.b as usize != n) {
                        return Err(invalid("ranges.owner"));
                    }
                }
            }
            x.world_contacts.copy_from_slice(ranges);
            x.ranges_hold = true;
        }
        x.gravity = s.gravity;
        x.world = s.world;
        x.materials.clone_from(&s.materials);
        x.stats = s.stats;
        x.spawned = s.spawned;
        x.groups = s.groups;
        x.order.extend_from_slice(&s.order);
        x.marks.copy_from_slice(&s.marks);
        x.contacts.extend_from_slice(&s.contacts);
        x.sleeping_contacts.extend_from_slice(&s.sleeping);
        *self = x;
        Ok(())
    }

    fn check_joints(&self) -> Result<(), EngineError> {
        let mut count = vec![0; self.config.bodies];
        for (_, j) in self.joints.iter() {
            let r = &j.row;
            let mut dynamic = false;
            for h in [Some(j.a), j.b].into_iter().flatten() {
                dynamic |= self.get(h).ok_or_else(|| invalid("joint.handle"))?.motion == Motion::Dynamic;
                count[h.slot()] += 1;
            }
            if !dynamic
                || Some(j.a) == j.b
                || r.a as usize >= count.len()
                || r.b as usize > count.len()
                || !r.anchor_a.is_finite()
                || !r.anchor_b.is_finite()
                || !r.frame_a.is_normalized()
                || !r.frame_b.is_normalized()
                || !r.between.is_finite()
                || !r.impulse.is_finite()
                || !r.turn_impulse.is_finite()
                || !r.motor_impulse.is_finite()
                || !r.limit_impulse.iter().all(|x| x.is_finite())
            {
                return Err(invalid("joint endpoints, frame or impulses"));
            }
            if let JointKind::Hinge { limits, speed, torque, friction } = r.kind {
                let end = 175f32.to_radians();
                if !speed.is_finite()
                    || !torque.is_finite()
                    || torque < 0.
                    || !friction.is_finite()
                    || friction < 0.
                    || limits.is_some_and(|(a, b)| !(-end..=0.).contains(&a) || !(0.0..=end).contains(&b))
                {
                    return Err(invalid("joint.motor, limits"));
                }
            }
        }
        if self.iter().any(|(h, b)| b.joints != count[h.slot()]) {
            return Err(invalid("body.joints"));
        }
        Ok(())
    }

    fn check_contact(&self, c: &Contact, w: &StaticWorld, triangles: &HashSet<u32>) -> Result<(), EngineError> {
        let part = |slot: u32, key: u32| {
            let h = self.handles.get(slot as usize).copied().flatten()?;
            let b = self.get(h)?;
            (key / 4 == slot && key % 4 < b.part_count).then(|| &self.colliders[b.parts[(key % 4) as usize] as usize])
        };
        let a = part(c.a, c.key.0).ok_or_else(|| invalid("contact.a"))?;
        let other = match c.object {
            ObjectId::Moving(i) if i == c.b && i != c.a => part(i, c.key.1),
            ObjectId::Solid(id) if c.b as usize == self.config.bodies && c.key.1 == SOLID | id => {
                w.solids.iter().find(|s| s.id == id)
            }
            ObjectId::Triangle(i)
                if c.b as usize == self.config.bodies
                    && c.key.1 == MESH
                    && triangles.contains(&i)
                    && c.warm.len == 0 =>
            {
                Some(a)
            }
            _ => None,
        }
        .ok_or_else(|| invalid("contact.b, key, object"))?;
        let vertices = |c: &Collider| c.shape().core(c.pose()).view().points.len();
        let (na, nb) = (vertices(a), vertices(other));
        if c.warm.len > 3
            || c.warm.pairs[..c.warm.len as usize].iter().any(|&(i, j)| i as usize >= na || j as usize >= nb)
        {
            return Err(invalid("contact.warm"));
        }
        if c.count > 4
            || !c.normal.is_finite()
            || (c.count > 0 && !c.normal.is_normalized())
            || c.points.iter().any(|p| !p.at.is_finite() || !p.gap.is_finite())
            || c.anchors.iter().any(|(a, b)| !a.is_finite() || !b.is_finite())
            || !c.impulses.friction.is_finite()
            || !c.impulses.twist.is_finite()
            || !c.impulses.normal.iter().all(|x| x.is_finite() && *x >= 0.)
        {
            return Err(invalid("contact.count, normal, points, anchors, impulses"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mutated_snapshots_are_atomic() {
        let mut b = Bodies::new(BodiesConfig { bodies: 2, joints: 1, contacts: 4, ..Default::default() });
        let world = StaticWorld::build(&[], &[]);
        for x in [0., 0.99] {
            b.spawn(&BodyDesc::dynamic(Shape::cuboid(Vec3::splat(0.5)).unwrap(), 50., Pose::at(Vec3::X * x)).unwrap());
        }
        b.step(&world, &mut EventQueue::new(2, WhenFull::Skip));
        let original = b.save();
        let mut seed = 91u32;
        for i in 0..100_000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let mut s = original.clone();
            let bad = seed | 0x80000000;
            match i % 10 {
                0 => s.order[0] = bad,
                1 => s.contacts[0].a = bad,
                2 => s.contacts[0].count = bad,
                3 => s.contacts[0].warm.len = bad as u8 | 128,
                4 => s.contacts[0].key.1 = bad,
                5 => s.ranges.as_mut().unwrap()[0].0 = bad,
                6 => s.spawned = u64::MAX - seed as u64,
                7 => s.parts[0].0 = Geometry::Sphere(-(seed as f32)),
                8 => s.config.bodies = bad as usize,
                _ => s.world = bad as u64,
            }
            assert!(b.restore(&s, &world).is_err());
        }
        assert_eq!(serde_json::to_string(&original).unwrap(), serde_json::to_string(&b.save()).unwrap());
    }
}
