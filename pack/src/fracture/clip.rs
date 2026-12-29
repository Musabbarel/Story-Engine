//! Clip convex polygons. Reconstruct caps from directed cut edges, preserving seam vertices.
use super::*;
use std::collections::BTreeMap;

type Key = [u64; 3];
fn key(p: V) -> Key {
    p.to_array().map(|x| if x == 0. { 0 } else { x.to_bits() })
}

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Corner {
    pub p: V,
    pub n: V,
    pub uv: DVec2,
    pub uv2: DVec2,
}
impl Corner {
    fn mix(self, b: Self, t: f64) -> Self {
        Self { p: self.p.lerp(b.p, t), n: self.n.lerp(b.n, t), uv: self.uv.lerp(b.uv, t), uv2: self.uv2.lerp(b.uv2, t) }
    }
}
#[derive(Clone)]
pub(super) struct Face {
    pub corners: Vec<Corner>,
    pub material: u32,
    pub other: Option<usize>,
}
#[derive(Clone, Copy)]
pub(super) struct Tri {
    pub v: [Corner; 3],
    pub material: u32,
    pub other: Option<usize>,
}
impl Tri {
    pub fn points(&self) -> [V; 3] {
        self.v.map(|v| v.p)
    }
    pub fn normal(&self) -> V {
        let [a, b, c] = self.points();
        (b - a).cross(c - a)
    }
}

pub(super) fn closed(tris: &[Tri]) -> Result<(), String> {
    let mut edges = BTreeMap::new();
    for (i, t) in tris.iter().enumerate() {
        if !t.normal().is_finite() || t.normal() == V::ZERO {
            return Err(format!("degenerate triangle {i}"));
        }
        let p = t.points();
        for j in 0..3 {
            let (a, b) = (p[j], p[(j + 1) % 3]);
            if edges.insert((key(a), key(b)), (a, b)).is_some() {
                return Err(format!("duplicate directed edge {a} to {b}"));
            }
        }
    }
    let mut open = edges.iter().filter(|((a, b), _)| !edges.contains_key(&(*b, *a))).map(|(_, v)| v);
    if let Some((a, b)) = open.next() {
        return Err(format!("{} open edges, first {a} to {b}", 1 + open.count()));
    }
    Ok(())
}

// Separating axes include in-plane normals for coplanar triangles. At a common vertex,
// only intersections beyond that vertex count.
fn intersects(a: [V; 3], b: [V; 3]) -> bool {
    let common: Vec<_> = a.iter().copied().filter(|p| b.contains(p)).collect();
    if let [u, v] = common[..] {
        let side =
            |t: [V; 3]| (v - u).cross(t.into_iter().find(|p| !common.contains(p)).unwrap_or(u) - u).normalize_or_zero();
        let (x, y) = (side(a), side(b));
        return x.dot(y) > 0. && x.cross(y).length() < 1e-12;
    }
    let shared = a.iter().find(|p| b.contains(p)).copied();
    let origin = shared.unwrap_or(a[0]);
    let edges = |p: [V; 3]| [p[1] - p[0], p[2] - p[1], p[0] - p[2]];
    let (x, y) = (edges(a), edges(b));
    let (n, m) = (x[0].cross(x[1]), y[0].cross(y[1]));
    let separated = |axis: V| {
        let span = |p: [V; 3]| {
            p.into_iter()
                .filter(|&p| Some(p) != shared)
                .map(|p| (p - origin).dot(axis))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), d| (l.min(d), h.max(d)))
        };
        let ((l, h), (u, v)) = (span(a), span(b));
        let tol = 1e-12 * axis.length() * x[0].length().max(y[0].length());
        if shared.is_some() {
            (h < -tol && u >= -tol) || (v < -tol && l >= -tol) || (h <= tol && u > tol) || (v <= tol && l > tol)
        } else {
            h < u - tol || v < l - tol
        }
    };
    !separated(n)
        && !separated(m)
        && !x.iter().any(|&e| separated(n.cross(e)) || y.iter().any(|&f| separated(e.cross(f))))
        && !y.iter().any(|&f| separated(m.cross(f)))
}
pub(super) fn validate(tris: &[Tri]) -> Result<(), String> {
    closed(tris)?;
    let mut boxes: Vec<_> = tris
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let [a, b, c] = t.points();
            (a.min(b).min(c), a.max(b).max(c), i)
        })
        .collect();
    boxes.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    for (k, &(lo, hi, i)) in boxes.iter().enumerate() {
        for &(l, h, j) in &boxes[k + 1..] {
            if l.x > hi.x {
                break;
            }
            if lo.cmple(h).all() && l.cmple(hi).all() && intersects(tris[i].points(), tris[j].points()) {
                return Err(format!("self intersection at triangles {i}, {j}"));
            }
        }
    }
    Ok(())
}

// Ear clipping on a collection of rings. If every ear contains a vertex of another
// ring, join the rings through the deepest such vertex inside a convex ear.
fn triangulate(mut rings: Vec<Vec<Corner>>, n: V) -> Result<Vec<[Corner; 3]>, String> {
    let mut out = Vec::new();
    let side = |a: V, b: V, c: V| (b - a).cross(c - a).dot(n);
    while !rings.is_empty() {
        let mut ear = None;
        let mut bridge = None;
        let mut score = 0.;
        for (r, v) in rings.iter().enumerate() {
            for i in 0..v.len() {
                let [a, b, c] = [v[(i + v.len() - 1) % v.len()], v[i], v[(i + 1) % v.len()]];
                let area = side(a.p, b.p, c.p);
                let eps = 1e-12 * (a.p - b.p).length() * (c.p - b.p).length();
                if area <= eps || area <= score {
                    continue;
                }
                let mut blocker = None;
                let mut depth = f64::NEG_INFINITY;
                for (s, w) in rings.iter().enumerate() {
                    for (j, d) in w.iter().enumerate() {
                        if [a.p, b.p, c.p].contains(&d.p) {
                            continue;
                        }
                        let h = side(c.p, a.p, d.p);
                        if h >= -eps && side(a.p, b.p, d.p) >= -eps && side(b.p, c.p, d.p) >= -eps && h > depth {
                            depth = h;
                            blocker = Some((s, j));
                        }
                    }
                }
                if let Some((s, j)) = blocker {
                    if s != r {
                        bridge = Some((r, i, s, j))
                    }
                } else {
                    score = area;
                    ear = Some((r, i, [a, b, c]));
                }
            }
        }
        if let Some((r, i, t)) = ear {
            out.push(t);
            rings[r].remove(i);
            if rings[r].len() == 2 {
                rings.swap_remove(r);
            }
        } else if let Some((r, i, s, j)) = bridge {
            let mut hole = rings[s].clone();
            hole.rotate_left(j);
            hole.push(hole[0]);
            hole.push(rings[r][i]);
            rings[r].splice(i + 1..i + 1, hole);
            rings.swap_remove(s);
        } else {
            return Err("cannot triangulate cut contour".into());
        }
    }
    Ok(out)
}

pub(super) fn cut(faces: &mut Vec<Face>, mid: V, n: V, other: usize, material: u32) -> Result<(), String> {
    let mut links = BTreeMap::new();
    let distance = |v: Corner| (v.p - mid).dot(n);
    for f in faces.iter_mut() {
        if f.corners.iter().all(|&c| distance(c) <= 0.) {
            continue;
        }
        let mut next = Vec::new();
        let (mut enter, mut leave) = (None, None);
        let mut a = *f.corners.last().ok_or("empty polygon")?;
        for &b in &f.corners {
            let (x, y) = (distance(a), distance(b));
            if (x <= 0.) != (y <= 0.) {
                // Always interpolate from inside so adjacent triangles agree bit for bit.
                let p = if x <= 0. { a.mix(b, x / (x - y)) } else { b.mix(a, y / (y - x)) };
                if x <= 0. {
                    leave = Some(p.p)
                } else {
                    enter = Some(p.p)
                }
                if x != 0. && y != 0. {
                    next.push(p)
                }
            }
            if y <= 0. {
                next.push(b)
            }
            a = b;
        }
        if next.len() >= 3 {
            if let (Some(a), Some(b)) = (enter, leave)
                && a != b
                && links.insert(key(a), (a, b)).is_some()
            {
                return Err("branching cut contour".into());
            }
        } else {
            next.clear()
        }
        f.corners = next;
    }
    faces.retain(|f| !f.corners.is_empty());
    let (u, v) = n.any_orthonormal_pair();
    let mut rings = Vec::new();
    while let Some((&start, _)) = links.first_key_value() {
        let mut k = start;
        let mut ring = Vec::new();
        loop {
            let (p, b) = links.remove(&k).ok_or("open cut contour")?;
            ring.push(Corner { p, n, uv: DVec2::new(p.dot(u), p.dot(v)), uv2: DVec2::ZERO });
            k = key(b);
            if k == start {
                break;
            }
        }
        if ring.len() < 3 {
            return Err("short cut contour".into());
        }
        rings.push(ring);
    }
    if rings.len() == 1 && convex(&rings[0], n) {
        faces.push(Face { corners: rings.remove(0), material, other: Some(other) });
    } else {
        for t in triangulate(rings, n)? {
            faces.push(Face { corners: t.to_vec(), material, other: Some(other) })
        }
    }
    Ok(())
}
fn convex(v: &[Corner], n: V) -> bool {
    (0..v.len()).all(|i| {
        let [a, b, c] = [i, i + 1, i + 2].map(|j| v[j % v.len()].p);
        (b - a).cross(c - b).dot(n) >= -1e-12 * (b - a).length() * (c - b).length()
    })
}
pub(super) fn finish(faces: Vec<Face>) -> Result<Vec<Tri>, String> {
    let mut out = Vec::new();
    for Face { corners, material, other } in faces {
        let a = corners[0].p;
        let n = corners.windows(2).map(|w| (w[0].p - a).cross(w[1].p - a)).sum::<V>().normalize_or_zero();
        for v in triangulate(vec![corners], n)? {
            let v = v.map(|mut c| {
                c.p = c.p.as_vec3().as_dvec3();
                c
            });
            out.push(Tri { v, material, other });
        }
    }
    closed(&out)?;
    Ok(out)
}
