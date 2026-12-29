//! Velocity solver: soft contacts with substeps ("TGS soft", after Erin Catto's Solver2D study).
//!
//! Each substep integrates velocities, solves the constraints with a soft pull towards zero overlap,
//! moves the bodies, and solves again without the pull ("relax"). The relax pass removes the speed that
//! the pull added, so pushing bodies apart creates no energy. Soft contacts need no hand-tuned
//! position correction, and small substeps carry tall stacks better than more iterations do.

use glam::{Mat3A, Quat, Vec3, Vec3A, Vec4};

use crate::core::step::FixedStep;

pub(super) const SUBSTEPS: usize = 8;
/// Contact stiffness in Hz, an eighth of the substep rate. Stiffer contacts made stacks shake.
const CONTACT_HERTZ: f32 = SUBSTEPS as f32 * 60.0 / 8.0;
const CONTACT_DAMPING: f32 = 10.0;
const JOINT_HERTZ: f32 = 60.0;
const JOINT_DAMPING: f32 = 2.0;
/// Fastest separation of overlapping bodies, metres per second.
const PUSH_OUT_SPEED: f32 = 3.0;
/// Slower impacts do not bounce, metres per second.
pub(super) const BOUNCE_SPEED: f32 = 1.0;
/// A quarter turn per substep; faster spin cannot be represented.
const MAX_SPIN: f32 = 0.5 * std::f32::consts::PI * (SUBSTEPS as f32) * 60.0;

pub(super) fn substep_seconds() -> f32 {
    FixedStep::dt_seconds() / SUBSTEPS as f32
}

/// Coefficients of a damped spring in impulse form.
#[derive(Clone, Copy)]
struct Soft {
    rate: f32,
    mass: f32,
    impulse: f32,
}

impl Soft {
    const RIGID: Self = Self { rate: 0.0, mass: 1.0, impulse: 0.0 };

    fn new(hertz: f32, damping: f32, h: f32) -> Self {
        let omega = std::f32::consts::TAU * hertz;
        let a1 = 2.0 * damping + h * omega;
        let a2 = h * omega * a1;
        let a3 = 1.0 / (1.0 + a2);
        Self { rate: omega / a1, mass: a2 * a3, impulse: a3 }
    }
}

/// Velocity and spin of a body. Kept apart from the rest: nearly all solver time goes here.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Speed {
    pub v: Vec3A,
    pub w: Vec3A,
}

/// Motion of the mass centre and small rotation since the start of the step.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Drift {
    pub moved: Vec3A,
    pub turned: Vec3A,
}

/// What else the solver knows of a body. Bodies that cannot be moved have zero inverse mass.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mover {
    pub rotation: Quat,
    pub inv_mass: f32,
    pub inv_inertia: Mat3A,
    /// Velocity change per substep from gravity.
    pub fall: Vec3A,
    /// Share of spin that damping leaves per substep.
    pub keep: f32,
}

impl Mover {
    /// The static world.
    pub const FIXED: Self =
        Self { rotation: Quat::IDENTITY, inv_mass: 0.0, inv_inertia: Mat3A::ZERO, fall: Vec3A::ZERO, keep: 1.0 };

    fn push(&self, speed: &mut Speed, impulse: Vec3A, arm: Vec3A) {
        speed.v += impulse * self.inv_mass;
        speed.w += self.inv_inertia * arm.cross(impulse);
    }
}

/// One direction in which two bodies push each other at one point.
#[derive(Clone, Copy, Default)]
struct Axis {
    turn_a: Vec3A,
    turn_b: Vec3A,
    spin_a: Vec3A,
    spin_b: Vec3A,
    mass: f32,
}

impl Axis {
    fn new(a: &Mover, b: &Mover, ra: Vec3A, rb: Vec3A, dir: Vec3A) -> Self {
        let (turn_a, turn_b) = (ra.cross(dir), rb.cross(dir));
        let (spin_a, spin_b) = (a.inv_inertia * turn_a, b.inv_inertia * turn_b);
        let k = a.inv_mass + b.inv_mass + turn_a.dot(spin_a) + turn_b.dot(spin_b);
        Self { turn_a, turn_b, spin_a, spin_b, mass: 1.0 / k }
    }
    fn speed(&self, a: &Speed, b: &Speed, dir: Vec3A) -> f32 {
        dir.dot(a.v - b.v) + self.turn_a.dot(a.w) - self.turn_b.dot(b.w)
    }
    /// `inv_mass` of `a` and of `b`.
    fn apply(&self, a: &mut Speed, b: &mut Speed, inv_mass: [f32; 2], dir: Vec3A, impulse: f32) {
        a.v += dir * (inv_mass[0] * impulse);
        a.w += self.spin_a * impulse;
        b.v -= dir * (inv_mass[1] * impulse);
        b.w -= self.spin_b * impulse;
    }
}

/// The normal direction at up to four points, one point per lane; unused lanes are zero.
///
/// The points are solved one after the other, as always, but on a copy of their speeds: an impulse at
/// point `i` changes all four speeds by `effect[i]`. The bodies are read and written only once.
#[derive(Clone, Copy, Default)]
struct Normals {
    turn_a: [Vec4; 3],
    turn_b: [Vec4; 3],
    spin_a: [Vec4; 3],
    spin_b: [Vec4; 3],
    effect: [Vec4; 4],
    mass: Vec4,
    gap: Vec4,
    impulse: Vec4,
    /// Sum over all substeps. Above zero only where the point really touched.
    total: Vec4,
    /// Relative speed along the normal before the step.
    approach: Vec4,
}

impl Normals {
    fn set(&mut self, i: usize, axis: &Axis, gap: f32, impulse: f32) {
        for k in 0..3 {
            self.turn_a[k][i] = axis.turn_a[k];
            self.turn_b[k][i] = axis.turn_b[k];
            self.spin_a[k][i] = axis.spin_a[k];
            self.spin_b[k][i] = axis.spin_b[k];
        }
        (self.mass[i], self.gap[i], self.impulse[i]) = (axis.mass, gap, impulse);
    }
    /// How much `linear` (motion of the centres) and the turning of both bodies part each point.
    fn parting(&self, linear: f32, a: Vec3A, b: Vec3A) -> Vec4 {
        let along = |t: &[Vec4; 3], w: Vec3A| t[0] * w.x + t[1] * w.y + t[2] * w.z;
        Vec4::splat(linear) + along(&self.turn_a, a) - along(&self.turn_b, b)
    }
    fn speeds(&self, a: &Speed, b: &Speed, normal: Vec3A) -> Vec4 {
        self.parting(normal.dot(a.v - b.v), a.w, b.w)
    }
    fn apply(&self, a: &mut Speed, b: &mut Speed, inv_mass: [f32; 2], normal: Vec3A, impulse: Vec4) {
        let sum = impulse.element_sum();
        let spin = |s: &[Vec4; 3]| Vec3A::new(s[0].dot(impulse), s[1].dot(impulse), s[2].dot(impulse));
        a.v += normal * (inv_mass[0] * sum);
        a.w += spin(&self.spin_a);
        b.v -= normal * (inv_mass[1] * sum);
        b.w -= spin(&self.spin_b);
    }
}

/// A contact made ready for the solver.
#[derive(Clone, Copy)]
pub(super) struct Row {
    pub a: u32,
    pub b: u32,
    count: u32,
    inv_mass: [f32; 2],
    /// Which contact of the step this is.
    pub contact: u32,
    soft: Soft,
    friction: f32,
    bounce: f32,
    normal: Vec3A,
    tangents: [Vec3A; 2],
    points: Normals,
    // Friction acts at the middle of the points: two directions and one twist.
    slides: [Axis; 2],
    slide_impulse: [f32; 2],
    /// Spin change of `a` and of `b` per unit of twist.
    twist_spin: [Vec3A; 2],
    twist_mass: f32,
    twist_impulse: f32,
    /// Mean distance of the points from their middle.
    reach: f32,
    /// Energy the normal impulses have put into the two bodies, joules. Tracked for bouncing contacts.
    work: f32,
}

/// What a contact brings to the solver and what it takes back.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Impulses {
    pub normal: [f32; 4],
    /// World-space friction impulse, and twist about the normal.
    pub friction: Vec3,
    pub twist: f32,
}

pub(super) struct Setup<'a> {
    pub a: u32,
    pub b: u32,
    pub contact: u32,
    pub normal: Vec3,
    /// Position relative to the centre of `a` and to the centre of `b`, and the gap.
    pub points: &'a [(Vec3, Vec3, f32)],
    pub friction: f32,
    pub bounce: f32,
    pub impulses: Impulses,
}

impl Row {
    pub fn new(movers: &[Mover], speeds: &[Speed], s: &Setup) -> Self {
        let (a, b) = (&movers[s.a as usize], &movers[s.b as usize]);
        let (sa, sb) = (&speeds[s.a as usize], &speeds[s.b as usize]);
        let h = substep_seconds();
        // Against something immovable the contact can be stiffer: only one body has to follow.
        let hertz = if a.inv_mass == 0.0 || b.inv_mass == 0.0 { 2.0 * CONTACT_HERTZ } else { CONTACT_HERTZ };
        let normal = Vec3A::from(s.normal);
        let (t1, t2) = s.normal.any_orthonormal_pair();
        let tangents = [Vec3A::from(t1), Vec3A::from(t2)];
        let mut points = Normals::default();
        let share = 1.0 / s.points.len() as f32;
        let (mut ma, mut mb) = (Vec3A::ZERO, Vec3A::ZERO);
        for (i, &(ra, rb, gap)) in s.points.iter().enumerate() {
            let (ra, rb) = (Vec3A::from(ra), Vec3A::from(rb));
            ma += ra * share;
            mb += rb * share;
            points.set(i, &Axis::new(a, b, ra, rb, normal), gap, s.impulses.normal[i]);
        }
        points.approach = points.speeds(sa, sb, normal);
        for i in 0..s.points.len() {
            let spin = |s: &[Vec4; 3]| Vec3A::new(s[0][i], s[1][i], s[2][i]);
            points.effect[i] = points.parting(a.inv_mass + b.inv_mass, spin(&points.spin_a), -spin(&points.spin_b));
        }
        let reach = s.points.iter().map(|p| Vec3A::from(p.0).distance(ma)).sum::<f32>() * share;
        let twist_spin = [a.inv_inertia * normal, b.inv_inertia * normal];
        let twist = normal.dot(twist_spin[0] + twist_spin[1]);
        Self {
            a: s.a,
            b: s.b,
            count: s.points.len() as u32,
            inv_mass: [a.inv_mass, b.inv_mass],
            contact: s.contact,
            soft: Soft::new(hertz, CONTACT_DAMPING, h),
            friction: s.friction,
            bounce: s.bounce,
            normal,
            tangents,
            points,
            slides: tangents.map(|t| Axis::new(a, b, ma, mb, t)),
            slide_impulse: [s.impulses.friction.dot(t1), s.impulses.friction.dot(t2)],
            twist_spin,
            twist_mass: if twist > 0.0 { 1.0 / twist } else { 0.0 },
            twist_impulse: s.impulses.twist,
            reach,
            work: 0.0,
        }
    }

    /// Repeats the impulses of the last substep, which are nearly right already.
    pub fn warm_start(&mut self, speeds: &mut [Speed]) {
        let (mut a, mut b) = (speeds[self.a as usize], speeds[self.b as usize]);
        let impulse = self.points.impulse;
        if self.bounce > 0.0 {
            let before = self.points.speeds(&a, &b, self.normal);
            self.points.apply(&mut a, &mut b, self.inv_mass, self.normal, impulse);
            self.work += 0.5 * impulse.dot(before + self.points.speeds(&a, &b, self.normal));
        } else {
            self.points.apply(&mut a, &mut b, self.inv_mass, self.normal, impulse);
        }
        for i in 0..2 {
            self.slides[i].apply(&mut a, &mut b, self.inv_mass, self.tangents[i], self.slide_impulse[i]);
        }
        a.w += self.twist_spin[0] * self.twist_impulse;
        b.w -= self.twist_spin[1] * self.twist_impulse;
        (speeds[self.a as usize], speeds[self.b as usize]) = (a, b);
    }

    pub fn solve(&mut self, speeds: &mut [Speed], drifts: &[Drift], inv_h: f32, pull: bool) {
        let (mut a, mut b) = (speeds[self.a as usize], speeds[self.b as usize]);
        // No friction in the pull pass: friction against the pull's own motion makes tall stacks sway.
        if !pull {
            self.solve_friction(&mut a, &mut b);
        }
        self.solve_normals(&mut a, &mut b, drifts, inv_h, pull);
        (speeds[self.a as usize], speeds[self.b as usize]) = (a, b);
    }

    fn solve_friction(&mut self, a: &mut Speed, b: &mut Speed) {
        let grip = self.friction * self.points.impulse.element_sum();
        let mut next = [0.0; 2];
        for i in 0..2 {
            let speed = self.slides[i].speed(a, b, self.tangents[i]);
            next[i] = self.slide_impulse[i] - self.slides[i].mass * speed;
        }
        let length = (next[0] * next[0] + next[1] * next[1]).sqrt();
        if length > grip {
            next = next.map(|x| x * grip / length);
        }
        for i in 0..2 {
            self.slides[i].apply(a, b, self.inv_mass, self.tangents[i], next[i] - self.slide_impulse[i]);
        }
        self.slide_impulse = next;
        let limit = grip * self.reach;
        let twist = (self.twist_impulse - self.twist_mass * self.normal.dot(a.w - b.w)).clamp(-limit, limit);
        a.w += self.twist_spin[0] * (twist - self.twist_impulse);
        b.w -= self.twist_spin[1] * (twist - self.twist_impulse);
        self.twist_impulse = twist;
    }

    fn solve_normals(&mut self, a: &mut Speed, b: &mut Speed, drifts: &[Drift], inv_h: f32, pull: bool) {
        let p = &mut self.points;
        let (da, db) = (&drifts[self.a as usize], &drifts[self.b as usize]);
        let gap = p.gap + p.parting(self.normal.dot(da.moved - db.moved), da.turned, db.turned);
        // Not touching yet: allow exactly the motion that closes the gap. Touching: pull softly.
        let open = gap.cmpgt(Vec4::ZERO);
        let (pull_bias, soft) = match pull {
            true => ((gap * self.soft.rate).max(Vec4::splat(-PUSH_OUT_SPEED)), self.soft),
            false => (Vec4::ZERO, Soft::RIGID),
        };
        let bias = Vec4::select(open, gap * inv_h, pull_bias);
        let mass = p.mass * Vec4::select(open, Vec4::ONE, Vec4::splat(soft.mass));
        let fixed = mass * bias + p.impulse * Vec4::select(open, Vec4::ZERO, Vec4::splat(soft.impulse));

        let (old, mass, fixed) = (p.impulse, mass.to_array(), fixed.to_array());
        let (before, mut after) = (old.to_array(), [0.0; 4]);
        let mut speed = p.speeds(a, b, self.normal);
        for i in 0..self.count as usize {
            let next = (before[i] - mass[i] * speed[i] - fixed[i]).max(0.0);
            let change = next - before[i];
            if self.bounce > 0.0 {
                self.work += change * (speed[i] + 0.5 * change * p.effect[i][i]);
            }
            speed += p.effect[i] * change;
            after[i] = next;
        }
        p.impulse = Vec4::from_array(after);
        p.apply(a, b, self.inv_mass, self.normal, p.impulse - old);
        if !pull {
            p.total += p.impulse;
        }
    }

    /// Runs once after the last substep.
    pub fn bounce(&mut self, speeds: &mut [Speed]) {
        if self.bounce == 0.0 {
            return;
        }
        let (mut a, mut b) = (speeds[self.a as usize], speeds[self.b as usize]);
        let p = &mut self.points;
        let mut speed = p.speeds(&a, &b, self.normal);
        let mut changes = Vec4::ZERO;
        for i in 0..self.count as usize {
            if p.approach[i] > -BOUNCE_SPEED || p.total[i] == 0.0 {
                continue;
            }
            // With several points or a turned body, bouncing each point back at full speed could create
            // energy. Give back at most what the contact has taken.
            let (mass, now) = (p.mass[i], speed[i]);
            let most = mass * ((now * now - 2.0 * self.work / mass).max(0.0).sqrt() - now);
            let change = (-mass * (now + self.bounce * p.approach[i])).clamp(0.0, most.max(0.0));
            self.work += change * (now + 0.5 * change / mass);
            speed += p.effect[i] * change;
            changes[i] = change;
        }
        p.apply(&mut a, &mut b, self.inv_mass, self.normal, changes);
        p.total += changes;
        p.impulse += changes;
        (speeds[self.a as usize], speeds[self.b as usize]) = (a, b);
    }

    pub fn impulses(&self) -> Impulses {
        let friction = self.tangents[0] * self.slide_impulse[0] + self.tangents[1] * self.slide_impulse[1];
        Impulses { normal: self.points.impulse.to_array(), friction: friction.into(), twist: self.twist_impulse }
    }

    /// Total normal impulse of the step and the largest approach speed before it.
    pub fn result(&self) -> (f32, f32) {
        (self.points.total.element_sum(), -self.points.approach.min_element().min(0.0))
    }
}

pub(super) fn integrate_velocities(movers: &[Mover], speeds: &mut [Speed], awake: &[u32]) {
    for &i in awake {
        let (m, s) = (&movers[i as usize], &mut speeds[i as usize]);
        if m.inv_mass > 0.0 {
            s.v += m.fall;
            s.w = (s.w * m.keep).clamp_length_max(MAX_SPIN);
        }
    }
}

pub(super) fn integrate_positions(movers: &mut [Mover], speeds: &[Speed], drifts: &mut [Drift], awake: &[u32], h: f32) {
    for &i in awake {
        let (m, s, d) = (&mut movers[i as usize], &speeds[i as usize], &mut drifts[i as usize]);
        d.moved += s.v * h;
        d.turned += s.w * h;
        let w = s.w * (0.5 * h);
        let q = m.rotation;
        m.rotation = (q + Quat::from_xyzw(w.x, w.y, w.z, 0.0) * q).normalize();
    }
}

// --------------------------------------------------------------- joints

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum JointKind {
    /// Holds the anchor points together. Turns freely.
    Ball,
    /// Turns about local X only.
    Hinge {
        limits: Option<(f32, f32)>,
        speed: f32,
        torque: f32,
        friction: f32,
    },
    Fixed,
}

/// A joint in solver form. Anchors and frames are local to each body, anchors from its mass centre.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct JointRow {
    pub a: u32,
    pub b: u32,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    pub frame_a: Quat,
    pub frame_b: Quat,
    /// Centre of `a` minus centre of `b` at the start of the step.
    pub between: Vec3,
    pub kind: JointKind,
    pub impulse: Vec3A,
    pub turn_impulse: Vec3A,
    pub motor_impulse: f32,
    pub limit_impulse: [f32; 2],
}

/// Rotation of `a` relative to `b` about the joint's X axis, -pi to pi.
pub(super) fn hinge_angle(a: Quat, b: Quat) -> f32 {
    let q = b.conjugate() * a;
    let angle = 2.0 * q.x.atan2(q.w);
    let pi = std::f32::consts::PI;
    if angle > pi {
        angle - 2.0 * pi
    } else if angle < -pi {
        angle + 2.0 * pi
    } else {
        angle
    }
}

impl JointRow {
    pub fn warm_start(&self, movers: &[Mover], speeds: &mut [Speed]) {
        let (ma, mb) = (&movers[self.a as usize], &movers[self.b as usize]);
        let (mut a, mut b) = (speeds[self.a as usize], speeds[self.b as usize]);
        ma.push(&mut a, self.impulse, Vec3A::from(ma.rotation * self.anchor_a));
        mb.push(&mut b, -self.impulse, Vec3A::from(mb.rotation * self.anchor_b));
        let axis = Vec3A::from(ma.rotation * self.frame_a * Vec3::X);
        let turn = self.turn_impulse + axis * (self.motor_impulse + self.limit_impulse[0] - self.limit_impulse[1]);
        a.w += ma.inv_inertia * turn;
        b.w -= mb.inv_inertia * turn;
        (speeds[self.a as usize], speeds[self.b as usize]) = (a, b);
    }

    pub fn solve(&mut self, movers: &[Mover], speeds: &mut [Speed], drifts: &[Drift], h: f32, pull: bool) {
        let (ma, mb) = (&movers[self.a as usize], &movers[self.b as usize]);
        let (mut a, mut b) = (speeds[self.a as usize], speeds[self.b as usize]);
        let soft = if pull { Soft::new(JOINT_HERTZ, JOINT_DAMPING, h) } else { Soft::RIGID };
        let inv_inertia = ma.inv_inertia + mb.inv_inertia;
        let (qa, qb) = (ma.rotation * self.frame_a, mb.rotation * self.frame_b);

        match &mut self.kind {
            JointKind::Ball => {}
            JointKind::Fixed => {
                let e = qa * qb.conjugate();
                let error = Vec3A::new(e.x, e.y, e.z) * (2.0f32).copysign(e.w);
                let aim = a.w - b.w + error * soft.rate;
                let change = -(inv_inertia.inverse() * aim) * soft.mass - self.turn_impulse * soft.impulse;
                self.turn_impulse += change;
                a.w += ma.inv_inertia * change;
                b.w -= mb.inv_inertia * change;
            }
            JointKind::Hinge { limits, speed, torque, friction } => {
                let axis = Vec3A::from(qa * Vec3::X);
                let mass = 1.0 / axis.dot(inv_inertia * axis);
                // Friction is a motor that aims at standing still.
                let (aim, strength) = if *torque > 0.0 { (*speed, *torque) } else { (0.0, *friction) };
                let next =
                    (self.motor_impulse - mass * ((a.w - b.w).dot(axis) - aim)).clamp(-strength * h, strength * h);
                let mut change = axis * (next - self.motor_impulse);
                a.w += ma.inv_inertia * change;
                b.w -= mb.inv_inertia * change;
                self.motor_impulse = next;

                if let Some((low, high)) = *limits {
                    let angle = hinge_angle(qa, qb);
                    for (i, room, sign) in [(0, angle - low, 1.0), (1, high - angle, -1.0)] {
                        let (bias, soft) = if room > 0.0 { (room / h, Soft::RIGID) } else { (soft.rate * room, soft) };
                        let turning = sign * (a.w - b.w).dot(axis);
                        let old = self.limit_impulse[i];
                        let next = (old - mass * soft.mass * (turning + bias) - soft.impulse * old).max(0.0);
                        change = axis * (sign * (next - old));
                        a.w += ma.inv_inertia * change;
                        b.w -= mb.inv_inertia * change;
                        self.limit_impulse[i] = next;
                    }
                }

                // Keep both axes parallel: no turning across the axis.
                let error = Vec3A::from(qb * Vec3::X).cross(axis);
                let (t1, t2) = axis.any_orthonormal_pair();
                let mut kept = Vec3A::ZERO;
                for t in [t1, t2] {
                    let mass = 1.0 / t.dot(inv_inertia * t);
                    let old = self.turn_impulse.dot(t);
                    let change =
                        -mass * soft.mass * ((a.w - b.w).dot(t) + soft.rate * error.dot(t)) - soft.impulse * old;
                    kept += t * (old + change);
                    a.w += ma.inv_inertia * (t * change);
                    b.w -= mb.inv_inertia * (t * change);
                }
                self.turn_impulse = kept;
            }
        }

        let ra = Vec3A::from(ma.rotation * self.anchor_a);
        let rb = Vec3A::from(mb.rotation * self.anchor_b);
        let error = Vec3A::from(self.between) + drifts[self.a as usize].moved - drifts[self.b as usize].moved + ra - rb;
        let speed = a.v + a.w.cross(ra) - b.v - b.w.cross(rb);
        // K = (ma + mb) E - [ra] Ia [ra] - [rb] Ib [rb], built column by column.
        let k = |m: &Mover, r: Vec3A, e: Vec3A| e * m.inv_mass + (m.inv_inertia * r.cross(e)).cross(r);
        let column = |e: Vec3A| k(ma, ra, e) + k(mb, rb, e);
        let k = Mat3A::from_cols(column(Vec3A::X), column(Vec3A::Y), column(Vec3A::Z));
        let change = -(k.inverse() * (speed + error * soft.rate)) * soft.mass - self.impulse * soft.impulse;
        self.impulse += change;
        ma.push(&mut a, change, ra);
        mb.push(&mut b, -change, rb);
        (speeds[self.a as usize], speeds[self.b as usize]) = (a, b);
    }
}
