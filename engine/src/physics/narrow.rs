//! Narrowphase. Every shape is a small point cloud inflated by a radius, so one method serves all
//! pairs: GJK for distance, Newton steps on that distance for sweeps, EPA for deep overlap.
//!
//! The maths runs in f64. glam has no f32 SIMD path for `Vec3`, so f64 costs little, and it removes
//! the tolerance tuning that f32 GJK needs for a 0.3 m capsule on a 100 m triangle.

use glam::{DVec3, Vec3};

use super::shape::MAX_HULL_VERTICES;

/// Gaps below this count as contact, in metres.
pub(super) const CONTACT: f64 = 1e-5;
/// Cores closer than this are treated as intersecting: their distance gives no direction.
const CORES_TOUCH: f64 = 1e-9;

/// Borrowed convex shape: the hull of `points` inflated by `radius`.
#[derive(Clone, Copy)]
pub(super) struct Convex<'a> {
    pub points: &'a [DVec3],
    pub radius: f64,
}

/// Owned storage behind a [`Convex`].
pub(super) struct Cloud {
    points: [DVec3; MAX_HULL_VERTICES],
    len: usize,
    radius: f64,
}

impl Cloud {
    pub fn new(points: impl IntoIterator<Item = DVec3>, radius: f32) -> Self {
        let mut c = Self { points: [DVec3::ZERO; MAX_HULL_VERTICES], len: 0, radius: f64::from(radius) };
        for (slot, p) in c.points.iter_mut().zip(points) {
            *slot = p;
            c.len += 1;
        }
        c
    }
    pub fn view(&self) -> Convex<'_> {
        Convex { points: &self.points[..self.len], radius: self.radius }
    }
}

// ------------------------------------------------------------------ GJK

/// A point of the Minkowski difference `a - b`, with the indices of the points it came from.
#[derive(Clone, Copy, Default)]
struct Vert {
    w: DVec3,
    a: u8,
    b: u8,
}

/// Up to four vertices and the weights of the point closest to the origin.
#[derive(Clone, Copy, Default)]
struct Simplex {
    v: [Vert; 4],
    weight: [f64; 4],
    len: usize,
}

/// The pair under test; `a` is moved by `offset`.
struct Pair<'a> {
    a: Convex<'a>,
    b: Convex<'a>,
    offset: DVec3,
}

/// Index of the point farthest along `dir`.
fn extreme(points: &[DVec3], dir: DVec3) -> u8 {
    let mut best = (0, points[0].dot(dir));
    for (i, p) in points.iter().enumerate().skip(1) {
        let d = p.dot(dir);
        if d > best.1 {
            best = (i as u8, d);
        }
    }
    best.0
}

impl Pair<'_> {
    /// Farthest point of `a - b` along `dir`, radii ignored.
    fn support(&self, dir: DVec3) -> Vert {
        self.vert(extreme(self.a.points, dir), extreme(self.b.points, -dir))
    }

    fn vert(&self, a: u8, b: u8) -> Vert {
        Vert { w: self.a.points[a as usize] + self.offset - self.b.points[b as usize], a, b }
    }

    fn on_b(&self, s: &Simplex) -> DVec3 {
        s.blend(|v| self.b.points[v.b as usize])
    }

    /// Runs GJK from `s` (empty, or warm from a nearby offset). Returns the vector from the closest
    /// point of `b` to the closest point of `a`, zero when the cores intersect.
    fn closest(&self, s: &mut Simplex) -> DVec3 {
        if s.len == 0 {
            *s = point(self.support(self.b.points[0] - self.a.points[0]));
        } else {
            for v in &mut s.v[..s.len] {
                *v = self.vert(v.a, v.b);
            }
            *s = reduce(s);
        }
        let mut gap = s.closest();
        for _ in 0..64 {
            let d2 = gap.length_squared();
            if d2 <= CORES_TOUCH * CORES_TOUCH {
                return DVec3::ZERO;
            }
            let p = self.support(-gap);
            let known = s.v[..s.len].iter().any(|v| v.a == p.a && v.b == p.b);
            if known || d2 - gap.dot(p.w) <= 1e-12 * d2 {
                break;
            }
            let mut grown = *s;
            grown.v[grown.len] = p;
            grown.len += 1;
            let next = reduce(&grown);
            let next_gap = next.closest();
            if next_gap.length_squared() >= d2 {
                break;
            }
            (*s, gap) = (next, next_gap);
        }
        gap
    }
}

impl Simplex {
    fn closest(&self) -> DVec3 {
        // Four vertices survive `reduce` only when the origin is inside.
        if self.len == 4 { DVec3::ZERO } else { self.blend(|v| v.w) }
    }
    fn blend(&self, f: impl Fn(&Vert) -> DVec3) -> DVec3 {
        self.v[..self.len].iter().zip(self.weight).map(|(v, w)| f(v) * w).sum()
    }
}

/// Smallest part of the simplex that holds its point closest to the origin.
fn reduce(s: &Simplex) -> Simplex {
    let [a, b, c, d] = s.v;
    match s.len {
        1 => point(a),
        2 => segment(a, b),
        3 => triangle(a, b, c),
        _ => tetrahedron(a, b, c, d),
    }
}

fn point(a: Vert) -> Simplex {
    let mut s = Simplex { len: 1, ..Default::default() };
    (s.v[0], s.weight[0]) = (a, 1.0);
    s
}

fn segment(a: Vert, b: Vert) -> Simplex {
    let ab = b.w - a.w;
    let t = -a.w.dot(ab) / ab.length_squared();
    if t >= 1.0 {
        return point(b);
    }
    // `t` is NaN for two equal points.
    if t <= 0.0 || t.is_nan() {
        return point(a);
    }
    Simplex { v: [a, b, a, a], weight: [1.0 - t, t, 0.0, 0.0], len: 2 }
}

fn triangle(a: Vert, b: Vert, c: Vert) -> Simplex {
    let (ab, ac) = (b.w - a.w, c.w - a.w);
    let n = ab.cross(ac);
    let n2 = n.length_squared();
    // Weights of the origin projected on the plane, times n2.
    let wa = b.w.cross(c.w).dot(n);
    let wb = c.w.cross(a.w).dot(n);
    let wc = a.w.cross(b.w).dot(n);
    let flat = n2 <= 1e-24 * ab.length_squared() * ac.length_squared();
    if !flat && wa > 0.0 && wb > 0.0 && wc > 0.0 {
        let sum = wa + wb + wc;
        return Simplex { v: [a, b, c, a], weight: [wa / sum, wb / sum, wc / sum, 0.0], len: 3 };
    }
    // Outside at least one edge: the answer lies on an edge that faces the origin.
    nearest([
        (flat || wc <= 0.0).then(|| segment(a, b)),
        (flat || wa <= 0.0).then(|| segment(b, c)),
        (flat || wb <= 0.0).then(|| segment(c, a)),
        None,
    ])
    .unwrap_or_else(|| point(a))
}

fn tetrahedron(a: Vert, b: Vert, c: Vert, d: Vert) -> Simplex {
    let face = |p: Vert, q: Vert, r: Vert, opposite: Vert| {
        let n = (q.w - p.w).cross(r.w - p.w);
        let height = (opposite.w - p.w).dot(n);
        // Four points in one plane hold nothing, whatever sign rounding gives `height`.
        let flat = height * height <= CORES_TOUCH * CORES_TOUCH * n.length_squared();
        let inside = !flat && -p.w.dot(n) * height > 0.0;
        (!inside).then(|| triangle(p, q, r))
    };
    nearest([face(a, b, c, d), face(a, c, d, b), face(a, d, b, c), face(b, d, c, a)]).unwrap_or(Simplex {
        v: [a, b, c, d],
        weight: [0.25; 4],
        len: 4,
    })
}

fn nearest(options: [Option<Simplex>; 4]) -> Option<Simplex> {
    let mut best: Option<(f64, Simplex)> = None;
    for s in options.into_iter().flatten() {
        let d2 = s.closest().length_squared();
        if best.as_ref().is_none_or(|b| d2 < b.0) {
            best = Some((d2, s));
        }
    }
    best.map(|b| b.1)
}

// ------------------------------------------------------------------ EPA

const MAX_FACES: usize = 128;
/// EPA stops when a face is this close to the true surface, in metres.
const EPA_TOLERANCE: f64 = 1e-6;

#[derive(Clone, Copy, Default)]
struct Face {
    v: [u8; 3],
    normal: DVec3,
    dist: f64,
}

/// Four support points that span a volume. `Err` gives a direction in which the cloud is flat.
fn spanning_tetrahedron(p: &Pair) -> Result<([Vert; 4], f64), DVec3> {
    let farthest = |dirs: &[DVec3], measure: &dyn Fn(Vert) -> f64| {
        let mut best = (Vert::default(), 0.0);
        for &d in dirs {
            let v = p.support(d);
            let m = measure(v);
            if m > best.1 {
                best = (v, m);
            }
        }
        (best.1 > CORES_TOUCH).then_some(best)
    };
    use DVec3 as V;
    let v0 = p.support(V::X);
    let axes = [V::NEG_X, V::Y, V::NEG_Y, V::Z, V::NEG_Z];
    let (v1, len) = farthest(&axes, &|v| (v.w - v0.w).length()).ok_or(V::Y)?;
    let along = (v1.w - v0.w) / len;
    let (e, f) = along.any_orthonormal_pair();
    let (v2, _) = farthest(&[e, -e, f, -f], &|v| (v.w - v0.w).cross(along).length()).ok_or(e)?;
    let n = along.cross(v2.w - v0.w).normalize();
    let (v3, thick) = farthest(&[n, -n], &|v| (v.w - v0.w).dot(n).abs()).ok_or(n)?;
    Ok(([v0, v1, v2, v3], thick))
}

/// Rough thickness of a point set: zero when it is flat, a line or a point.
pub(super) fn thickness(points: &[Vec3]) -> f64 {
    let cloud = Cloud::new(points.iter().map(|p| p.as_dvec3()), 0.0);
    let origin = Convex { points: &[DVec3::ZERO], radius: 0.0 };
    spanning_tetrahedron(&Pair { a: cloud.view(), b: origin, offset: DVec3::ZERO }).map_or(0.0, |t| t.1)
}

/// Shortest way out for intersecting cores: `(depth, direction to move a, point on b)`.
fn penetration(p: &Pair, s: &Simplex) -> (f64, DVec3, DVec3) {
    let mut verts = [Vert::default(); MAX_FACES / 2];
    match spanning_tetrahedron(p) {
        Ok((t, _)) => verts[..4].copy_from_slice(&t),
        Err(flat) => return (0.0, flat, p.on_b(s)),
    }
    let mut vert_count = 4;
    let inner = (verts[0].w + verts[1].w + verts[2].w + verts[3].w) * 0.25;
    if (verts[1].w - verts[0].w).cross(verts[2].w - verts[0].w).dot(verts[0].w - inner) < 0.0 {
        verts.swap(1, 2);
    }
    let face = |verts: &[Vert], v: [u8; 3]| {
        let [a, b, c] = v.map(|i| verts[i as usize].w);
        let n = (b - a).cross(c - a);
        let len = n.length();
        if len > 1e-18 {
            Face { v, normal: n / len, dist: a.dot(n) / len }
        } else {
            // A sliver from coplanar points: keeps the surface closed, never chosen, never removed.
            Face { v, normal: DVec3::ZERO, dist: f64::INFINITY }
        }
    };
    let mut faces = [Face::default(); MAX_FACES];
    let mut face_count = 4;
    for (slot, v) in faces.iter_mut().zip([[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]]) {
        *slot = face(&verts, v);
    }

    loop {
        let best = *faces[..face_count].iter().min_by(|x, y| x.dist.total_cmp(&y.dist)).expect("never empty");
        let new = p.support(best.normal);
        let done = new.w.dot(best.normal) - best.dist <= EPA_TOLERANCE;
        // A closed triangle surface with V vertices has 2V - 4 faces, so `faces` always has room.
        if done || vert_count == verts.len() {
            let [a, b, c] = best.v.map(|i| verts[i as usize]);
            return (best.dist.max(0.0), -best.normal, p.on_b(&triangle(a, b, c)));
        }
        // Remove the faces the new vertex can see, and close the hole along its rim.
        let mut rim = [(0u8, 0u8); MAX_FACES * 3];
        let mut rim_len = 0;
        let mut i = 0;
        while i < face_count {
            let f = faces[i];
            if new.w.dot(f.normal) - f.dist <= 1e-10 {
                i += 1;
                continue;
            }
            for (from, to) in [(f.v[0], f.v[1]), (f.v[1], f.v[2]), (f.v[2], f.v[0])] {
                if let Some(k) = rim[..rim_len].iter().position(|&e| e == (to, from)) {
                    rim_len -= 1;
                    rim[k] = rim[rim_len];
                } else {
                    rim[rim_len] = (from, to);
                    rim_len += 1;
                }
            }
            face_count -= 1;
            faces[i] = faces[face_count];
        }
        let index = vert_count as u8;
        verts[vert_count] = new;
        vert_count += 1;
        for &(from, to) in &rim[..rim_len] {
            faces[face_count] = face(&verts, [from, to, index]);
            face_count += 1;
        }
    }
}

// -------------------------------------------------------------- queries

/// Contact seen from `a`: `normal` points from `b` to `a`, `point` lies on the surface of `b`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Contact {
    /// Sweep: distance travelled. Overlap: penetration depth.
    pub distance: f64,
    pub normal: DVec3,
    pub point: DVec3,
    pub inside: bool,
}

/// Overlap depth, negative while there is a gap.
fn contact(p: &Pair, s: &Simplex, gap: DVec3) -> (f64, DVec3, DVec3) {
    let radii = p.a.radius + p.b.radius;
    let dist = gap.length();
    if dist > 0.0 {
        let n = gap / dist;
        return (radii - dist, n, p.on_b(s) + n * p.b.radius);
    }
    let (depth, n, on_b) = penetration(p, s);
    (depth + radii, n, on_b + n * p.b.radius)
}

pub(super) fn overlap(a: Convex, b: Convex) -> Option<Contact> {
    let pair = Pair { a, b, offset: DVec3::ZERO };
    let mut s = Simplex::default();
    let gap = pair.closest(&mut s);
    let radii = a.radius + b.radius;
    if gap.length_squared() > radii * radii {
        return None;
    }
    let (distance, normal, point) = contact(&pair, &s, gap);
    Some(Contact { distance, normal, point, inside: true })
}

/// Vertex pairs that spanned the last answer of `separate` for a pair of shapes.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Warm {
    pub(super) pairs: [(u8, u8); 3],
    pub(super) len: u8,
}

/// Direction from core `b` to core `a`, the closest point of `b`, and a bit for each corner of `b`
/// that carries that point (0 when the cores intersect). Faster with `warm` from the step before.
pub(super) fn separate(a: Convex, b: Convex, warm: &mut Warm) -> (DVec3, DVec3, u32) {
    let pair = Pair { a, b, offset: DVec3::ZERO };
    let mut s = Simplex { len: warm.len as usize, ..Default::default() };
    for (v, p) in s.v.iter_mut().zip(&warm.pairs[..s.len]) {
        (v.a, v.b) = *p;
    }
    let gap = pair.closest(&mut s);
    warm.len = s.len.min(3) as u8;
    for (p, v) in warm.pairs.iter_mut().zip(&s.v) {
        *p = (v.a, v.b);
    }
    if gap == DVec3::ZERO {
        let (_, normal, on_b) = penetration(&pair, &s);
        return (normal, on_b, 0);
    }
    (gap.normalize(), pair.on_b(&s), s.v[..s.len].iter().fold(0, |bits, v| bits | 1 << v.b))
}

/// Moves `a` along `dir` (unit, or zero for a test in place) by at most `max`.
///
/// The gap between two convex shapes is a convex function of the distance travelled. Newton steps on
/// it therefore never pass the first contact, and a gap that has stopped shrinking never closes.
///
/// `ignore_leaving`: a start in overlap blocks only motion that goes deeper.
pub(super) fn sweep(a: Convex, b: Convex, dir: DVec3, max: f64, ignore_leaving: bool) -> Option<Contact> {
    let mut pair = Pair { a, b, offset: DVec3::ZERO };
    let mut s = Simplex::default();
    let radii = a.radius + b.radius;
    let mut gap = pair.closest(&mut s);
    if gap.length() - radii <= CONTACT {
        let (depth, normal, point) = contact(&pair, &s, gap);
        let inside = depth > CONTACT;
        // Sliding along a contact is not entering it. The bound is above the f32 error of `dir`.
        let entering = -dir.dot(normal) > 1e-5;
        let hit = entering || (inside && !ignore_leaving);
        return hit.then_some(Contact { distance: 0.0, normal, point, inside });
    }
    let mut t = 0.0;
    // Each step at least halves the remaining distance; 64 is far more than f64 can use.
    for _ in 0..64 {
        let dist = gap.length();
        if dist - radii <= CONTACT {
            break;
        }
        let closing = -dir.dot(gap / dist);
        if closing <= 0.0 {
            return None;
        }
        // Aim just short of contact: the last gap then still has a direction, which is the normal.
        t += (dist - radii - 0.5 * CONTACT) / closing;
        if t > max {
            return None;
        }
        pair.offset = dir * t;
        gap = pair.closest(&mut s);
    }
    let normal = gap.normalize();
    Some(Contact { distance: t, normal, point: pair.on_b(&s) + normal * b.radius, inside: false })
}

/// Two-sided. Returns the distance. A ray inside the triangle's plane misses.
pub(super) fn ray_triangle(origin: DVec3, dir: DVec3, max: f64, tri: &[DVec3; 3]) -> Option<f64> {
    // Slightly wider than the triangle, so a ray through a shared edge cannot slip between two.
    const EDGE: f64 = 1e-9;
    let (e1, e2) = (tri[1] - tri[0], tri[2] - tri[0]);
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det == 0.0 {
        return None;
    }
    let inv = 1.0 / det;
    let s = origin - tri[0];
    let u = s.dot(h) * inv;
    if !(-EDGE..=1.0 + EDGE).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    if v < -EDGE || u + v > 1.0 + EDGE {
        return None;
    }
    let t = e2.dot(q) * inv;
    (0.0..=max).contains(&t).then_some(t)
}

/// Vector from the core of `b` to the core of `a` moved by `offset`; zero when they intersect.
#[cfg(test)]
pub(super) fn gap(a: Convex, b: Convex, offset: DVec3) -> DVec3 {
    Pair { a, b, offset }.closest(&mut Simplex::default())
}
