use super::*;
use crate::tex::Pixels;
use angine_engine::physics::{Filter, ObjectId, Scene, StaticWorld, Triangle};
use std::f32::consts::{PI, TAU};
#[derive(Debug)]
pub(super) struct Face {
    pub pts: [Vec3; 3],
    pub normal: Vec3,
    pub uv: [Vec2; 3],
    pub supplied: [Vec2; 3],
    pub material: Option<usize>,
    pub layer: usize,
    pub density: f32,
}
impl Face {
    pub fn at(&self, w: Vec3) -> Vec3 {
        let [a, b, c] = self.pts;
        a * w.x + b * w.y + c * w.z
    }
    fn weights(&self, p: Vec3) -> Vec3 {
        let [a, b, c] = self.pts;
        let d = (b - a).cross(c - a).dot(self.normal);
        let v = (p - a).cross(c - a).dot(self.normal) / d;
        let w = (b - a).cross(p - a).dot(self.normal) / d;
        Vec3::new(1. - v - w, v, w)
    }
}
struct Rng(u32);
impl Rng {
    fn unit(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x >> 8) as f32 / 16777216.
    }
    fn disk(&mut self, n: Vec3) -> Vec3 {
        let (a, b) = n.any_orthonormal_pair();
        let (s, c) = (TAU * self.unit()).sin_cos();
        (a * s + b * c) * self.unit().sqrt()
    }
}
#[derive(Default, Clone, Copy)]
pub(super) struct Sample {
    pub color: Vec3,
    pub vector: Vec3,
}
impl Sample {
    fn add(&mut self, c: Vec3, d: Vec3) {
        self.color += c;
        self.vector += d * c.element_sum()
    }
}
pub(super) struct World<'a> {
    pub z: &'a Zone,
    pub s: Settings,
    model: &'a Model,
    images: &'a [Option<Pixels>],
    world: StaticWorld,
    emit: Vec<(usize, f32)>,
}
const EPS: f32 = 0.001;
impl<'a> World<'a> {
    pub fn new(z: &'a Zone, model: &'a Model, images: &'a [Option<Pixels>], s: Settings) -> Self {
        let tris: Vec<_> = z
            .faces
            .iter()
            .map(|f| {
                let [a, b, c] = f.pts;
                Triangle::new(a, b, c)
            })
            .collect();
        let mut emit = vec![];
        for (i, f) in z.faces.iter().enumerate() {
            if let Some(j) = f.material
                && Vec3::from(model.materials[j].emissive).max_element() > 0.
            {
                let [a, b, c] = f.pts;
                emit.push((i, (b - a).cross(c - a).length() * 0.5))
            }
        }
        Self { z, model, images, s, world: StaticWorld::build(&tris, &[]), emit }
    }
    fn texture(&self, f: &Face, w: Vec3, id: Option<usize>) -> glam::Vec4 {
        let Some(im) = id.and_then(|i| self.images[i].as_ref()) else { return glam::Vec4::ONE };
        let [a, b, c] = f.uv;
        let uv = (a * w.x + b * w.y + c * w.z).rem_euclid(Vec2::ONE);
        let x = (uv.x * im.width as f32) as u32 % im.width;
        let y = (uv.y * im.height as f32) as u32 % im.height;
        let i = ((x + y * im.width) * 4) as usize;
        let v = glam::Vec4::from_array(std::array::from_fn(|j| im.rgba[i + j] as f32 / 255.));
        v.truncate().powf(2.2).extend(v.w)
    }
    pub fn material(&self, f: &Face, w: Vec3) -> (Vec3, Vec3) {
        let Some(i) = f.material else { return (Vec3::ONE, Vec3::ZERO) };
        let a = &self.model.materials[i];
        (
            glam::Vec4::from(a.base_color).truncate() * self.texture(f, w, a.base_image).truncate(),
            Vec3::from(a.emissive) * self.texture(f, w, a.emissive_image).truncate(),
        )
    }
    pub fn hit(&self, mut p: Vec3, d: Vec3, mut max: f32) -> Option<(usize, Vec3, Vec3)> {
        let scene = Scene { world: &self.world, moving: &[] };
        while max > 0. {
            let h = scene.raycast(p, d, max, Filter::ALL)?;
            let ObjectId::Triangle(i) = h.object else { return None };
            let f = &self.z.faces[i as usize];
            if let Some(k) = f.material {
                let a = &self.model.materials[k];
                if a.alpha_cutoff > 0.
                    && a.base_color[3] * self.texture(f, f.weights(h.point), a.base_image).w < a.alpha_cutoff
                {
                    p = h.point + d * EPS;
                    max -= h.distance + EPS;
                    continue;
                }
            }
            return Some((i as usize, h.point, h.normal));
        }
        None
    }
    pub fn clear(&self, a: Vec3, b: Vec3) -> bool {
        self.hit(a, (b - a).normalize_or_zero(), a.distance(b) - EPS).is_none()
    }
    fn direct(&self, p: Vec3, n: Vec3, r: &mut Rng, out: &mut [Sample; 3]) {
        for &(l, size, k) in &self.z.lights {
            let sun = matches!(l.kind, Kind::Directional);
            let mut delta = if sun { -l.direction } else { l.position - p };
            if size > 0. && delta.length_squared() > 0. {
                delta += r.disk(delta.normalize()) * size
            }
            let dist = delta.length();
            if dist < EPS || dist >= l.range {
                continue;
            }
            let d = delta / dist;
            let mut gain = n.dot(d).max(0.) / PI;
            if !sun {
                gain *= (1. - (dist / l.range).powi(4)).powi(2) / dist.powi(2)
            }
            if let Kind::Spot { inner, outer } = l.kind {
                gain *= ((-d.dot(l.direction) - outer.cos()) / (inner.cos() - outer.cos())).clamp(0., 1.).powi(2)
            }
            if gain > 0. && self.hit(p, d, if sun { 1e6 } else { dist - EPS }).is_none() {
                out[k].add(l.color * gain, d)
            }
        }
        // Balance heuristic between a sampled emitter and the cosine ray below.
        // gain is the ratio of their solid-angle PDFs (cosine / area).
        if !self.emit.is_empty() {
            let (i, area) = self.emit[(r.unit() * self.emit.len() as f32) as usize];
            let f = &self.z.faces[i];
            let u = r.unit().sqrt();
            let v = r.unit();
            let w = Vec3::new(1. - u, u * (1. - v), u * v);
            let q = f.at(w);
            let delta = q - p;
            let d = delta.normalize_or_zero();
            let gain = n.dot(d).max(0.) * (-f.normal.dot(d)).max(0.) * area * self.emit.len() as f32
                / (PI * delta.length_squared().max(EPS * EPS));
            if gain > 0. && self.clear(p, q) {
                out[f.layer].add(self.material(f, w).1 * (gain / (1. + gain)), d)
            }
        }
    }
    pub fn shade(&self, p: Vec3, n: Vec3, seed: u32) -> [Sample; 3] {
        let mut out = [Sample::default(); 3];
        let mut rng = Rng(seed.wrapping_mul(2654435761) | 1);
        for _ in 0..self.s.samples {
            let (mut pos, mut normal, mut throughput, mut first) = (p, n, Vec3::ONE, Vec3::ZERO);
            for depth in 0..=self.s.bounces {
                let mut local = [Sample::default(); 3];
                self.direct(pos, normal, &mut rng, &mut local);
                for (o, l) in out.iter_mut().zip(local) {
                    if depth == 0 {
                        o.color += l.color;
                        o.vector += l.vector
                    } else {
                        o.add(throughput * l.color, first)
                    }
                }
                let disk = rng.disk(normal);
                let d = disk + normal * (1. - disk.length_squared()).max(0.).sqrt();
                if depth == 0 {
                    first = d
                }
                let Some((i, q, nn)) = self.hit(pos, d, 1e6) else {
                    out[0].add(throughput * self.s.sky, first);
                    break;
                };
                let f = &self.z.faces[i];
                let (base, emission) = self.material(f, f.weights(q));
                if emission.max_element() > 0. && f.normal.dot(d) < 0. {
                    let [a, b, c] = f.pts;
                    let area = (b - a).cross(c - a).length() * 0.5;
                    let ratio = normal.dot(d).max(0.) * (-f.normal.dot(d)) * area * self.emit.len() as f32
                        / (PI * pos.distance_squared(q).max(EPS * EPS));
                    out[f.layer].add(throughput * emission * (ratio / (1. + ratio)), first);
                }
                throughput *= base.clamp(Vec3::ZERO, Vec3::ONE);
                normal = nn;
                pos = q + normal * EPS;
            }
        }
        for a in &mut out {
            a.color /= self.s.samples as f32;
            a.vector /= self.s.samples as f32
        }
        out
    }
    pub fn reflection(&self, p: Vec3, d: Vec3, seed: u32) -> Vec3 {
        let Some((i, q, n)) = self.hit(p, d, 1e6) else { return sky(d, self.s.sky, seed) };
        let f = &self.z.faces[i];
        let (base, e) = self.material(f, f.weights(q));
        e + base * self.shade(q + n * EPS, n, seed).iter().map(|v| v.color).sum::<Vec3>()
    }
}
pub(super) fn sky(d: Vec3, c: Vec3, seed: u32) -> Vec3 {
    let a = d.dot(Vec3::new(0.12, 0.32, -1.).normalize()).max(0.);
    let stars = if d.y > 0.05 && Rng(seed.wrapping_mul(173597) | 1).unit() < 0.006 { 0.55 } else { 0. };
    c * (1.6 - 1.45 * d.y.max(0.).sqrt())
        + Vec3::new(0.65, 0.78, 1.) * (stars + 0.17 * a.powi(60) + if a > 0.9993 { 3. } else { 0. })
}
