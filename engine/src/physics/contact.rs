//! Contact manifolds: up to four points where two shapes touch, with ids that survive small motion.

use glam::{DVec3, Vec3};

use super::narrow::{self, Convex, Warm};

/// Contacts are made this far ahead of touching, in metres, so a tilting box has all its corners.
pub(super) const MARGIN: f32 = 0.02;
/// Above this cosine a contact direction counts as the face's own normal.
const FACE: f32 = 0.98;
/// Corners of a face that is cut by another: at most 32 plus one per cut.
const MAX_CORNERS: usize = 64;
/// Candidates kept before the choice of four.
const MAX_POINTS: usize = 16;

#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Point {
    /// Midway between the surfaces, relative to `origin`.
    pub at: Vec3,
    /// Negative when the shapes overlap.
    pub gap: f32,
    /// Below 64: a corner of the shape. Otherwise the crossing of two edges.
    pub id: u32,
}

/// Points that share one direction, which points from `b` to `a`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Points {
    pub normal: Vec3,
    list: [Point; MAX_POINTS],
    len: usize,
}

impl Points {
    pub fn new(normal: Vec3) -> Self {
        Self { normal, list: [Point::default(); MAX_POINTS], len: 0 }
    }
    pub fn as_slice(&self) -> &[Point] {
        &self.list[..self.len]
    }
    pub fn add(&mut self, p: Point) {
        // The same corner over two triangles, or both ends of a segment clipped to one place.
        let same = |q: &Point| q.id == p.id || q.at.distance_squared(p.at) < 1e-8;
        if self.as_slice().iter().any(same) {
            return;
        }
        if self.len == MAX_POINTS {
            self.reduce();
        }
        self.list[self.len] = p;
        self.len += 1;
    }

    /// Keeps the four points that carry the most: the deepest, then those that span the widest area.
    pub fn reduce(&mut self) {
        if self.len <= 4 {
            return;
        }
        let along = self.normal.any_orthonormal_vector();
        let side = |a: Vec3, b: Vec3, p: Vec3| (b - a).cross(p - a).dot(self.normal);
        let list = &self.list[..self.len];
        // The small second term makes the choice stable while all depths are nearly equal.
        let first = pick(list, |p| 0.05 * p.at.dot(along) - p.gap);
        let second = pick(list, |p| p.at.distance_squared(first.at));
        let third = pick(list, |p| side(first.at, second.at, p.at).abs());
        let turn = side(first.at, second.at, third.at).signum();
        // Farthest outside the triangle of the first three.
        let fourth = pick(list, |p| {
            let out = |a: Point, b: Point| -turn * side(a.at, b.at, p.at);
            out(first, second).max(out(second, third)).max(out(third, first))
        });
        self.len = 0;
        for p in [first, second, third, fourth] {
            self.add(p);
        }
    }
}

fn pick(list: &[Point], score: impl Fn(&Point) -> f32) -> Point {
    let mut best = (score(&list[0]), list[0]);
    for p in &list[1..] {
        let s = score(p);
        if s > best.0 {
            best = (s, *p);
        }
    }
    best.1
}

/// One side of a contact: all points of the shape and the face towards the other side.
#[derive(Clone, Copy)]
pub(super) struct Side<'a> {
    pub full: Convex<'a>,
    /// Outward face normal.
    pub normal: Vec3,
    /// The face, counter-clockwise from outside. One corner for a ball, two for a capsule.
    pub corners: &'a [u8],
}

type Loop = ([(Vec3, u32); MAX_CORNERS], usize);

impl Side<'_> {
    fn outline(&self, origin: DVec3) -> Loop {
        let mut out = ([(Vec3::ZERO, 0); MAX_CORNERS], self.corners.len());
        for (slot, &i) in out.0.iter_mut().zip(self.corners) {
            *slot = ((self.full.points[i as usize] - origin).as_vec3(), u32::from(i));
        }
        out
    }
}

/// Fills `out` with the points where the gap along `out.normal` is below `margin`.
///
/// `on_b` is the closest point of `b` that GJK found. It is used when no face fits the direction,
/// for example where two edges cross. Without it only faces make contact.
pub(super) fn collide(a: &Side, b: &Side, on_b: Option<DVec3>, origin: DVec3, margin: f32, out: &mut Points) {
    let n = out.normal;
    let (ra, rb) = (a.full.radius as f32, b.full.radius as f32);
    let fit = |s: &Side, n: Vec3| if s.corners.len() < 3 { 0.0 } else { s.normal.dot(n) };
    let (fit_a, fit_b) = (fit(a, -n), fit(b, n));
    // `b` is preferred when both fit, so the choice does not flip from step to step.
    let a_is_base = fit_a > fit_b + 0.001;
    let (base, other, up) = if a_is_base { (a, b, -n) } else { (b, a, n) };
    let two_segments = a.corners.len() == 2 && b.corners.len() == 2 && {
        let axis = |s: &Side| (s.full.points[1] - s.full.points[0]).normalize_or_zero();
        axis(a).cross(axis(b)).length() < 0.05
    };
    if fit_a.max(fit_b) > FACE || two_segments {
        let floor = base.outline(origin);
        // Two segments have no face: use the plane through one of them that faces the other.
        let face = if two_segments { n } else { base.normal };
        let mut clipped = other.outline(origin);
        let count = floor.1;
        for i in 0..count {
            let (p, q) = (floor.0[i], floor.0[(i + 1) % count]);
            let outward = if two_segments { p.0 - q.0 } else { (q.0 - p.0).cross(face) };
            clip(&mut clipped, p.0, outward, 64 * (1 + p.1));
        }
        let slant = face.dot(up);
        for &(at, id) in &clipped.0[..clipped.1] {
            let cores = (at - floor.0[0].0).dot(face) / slant;
            let gap = cores - ra - rb;
            if gap < margin {
                // `at` lies on the core of `other`; go down to the middle of the gap.
                let other_radius = if a_is_base { rb } else { ra };
                out.add(Point { at: at - up * (other_radius + 0.5 * gap), gap, id: id | u32::from(a_is_base) << 31 });
            }
        }
        if out.len > 0 {
            return;
        }
    }
    let Some(on_b) = on_b else { return };
    let n = n.as_dvec3();
    let low_a = a.full.points.iter().map(|p| p.dot(n)).fold(f64::INFINITY, f64::min);
    let high_b = b.full.points.iter().map(|p| p.dot(n)).fold(f64::NEG_INFINITY, f64::max);
    let gap = (low_a - high_b) as f32 - ra - rb;
    if gap < margin {
        let at = on_b + n * (high_b - on_b.dot(n) + f64::from(rb + 0.5 * gap)) - origin;
        out.add(Point { at: at.as_vec3(), gap, id: u32::MAX });
    }
}

/// Cuts away what lies beyond the plane through `at` with normal `outward`.
fn clip(shape: &mut Loop, at: Vec3, outward: Vec3, edge: u32) {
    let len = shape.1;
    // Most edges cut nothing.
    if shape.0[..len].iter().all(|p| (p.0 - at).dot(outward) <= 0.0) {
        return;
    }
    let old = shape.0;
    let mut n = 0;
    let mut put = |p: (Vec3, u32)| {
        if n < MAX_CORNERS {
            shape.0[n] = p;
            n += 1;
        }
    };
    for i in 0..len {
        let (p, q) = (old[i], old[(i + 1) % len]);
        let (dp, dq) = ((p.0 - at).dot(outward), (q.0 - at).dot(outward));
        if dp <= 0.0 {
            put(p);
        }
        if (dp <= 0.0) != (dq <= 0.0) {
            // Entering and leaving through the same edge are different points.
            let id = edge * 2 + u32::from(dp <= 0.0) + (p.1 & 63) * 8192;
            put((p.0.lerp(q.0, dp / (dp - dq)), id));
        }
    }
    shape.1 = n;
}

/// The direction in which a triangle pushes `a`, with the closest triangle point when the contact is
/// on an edge or corner that sticks out.
///
/// On a seam the direction is always the triangle's own normal: a body that slides over a floor must
/// not feel the edges between its triangles.
pub(super) fn triangle_normal(
    core: Convex,
    center: DVec3,
    tri: &[DVec3; 3],
    edges: u8,
    warm: &mut Warm,
) -> (DVec3, Option<DVec3>) {
    let n = (tri[1] - tri[0]).cross(tri[2] - tri[0]).normalize();
    let front = (center - tri[0]).dot(n) >= 0.0;
    let up = if front { n } else { -n };
    let active = if front { edges & 7 } else { edges >> 3 };
    if active == 0 {
        return (up, None);
    }
    let (normal, on_b, corners) = narrow::separate(core, Convex { points: tri, radius: 0.0 }, warm);
    let catches = match corners {
        // Edge e joins the corners e and e + 1.
        0b011 => active & 1 != 0,
        0b110 => active & 2 != 0,
        0b101 => active & 4 != 0,
        0b001 => active & 0b101 != 0,
        0b010 => active & 0b011 != 0,
        0b100 => active & 0b110 != 0,
        // The inside of the face, or cores that already intersect.
        _ => false,
    };
    if catches { (normal, Some(on_b)) } else { (up, None) }
}
