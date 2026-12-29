//! Fixed-step CPU particles. See docs/ai/particles.md.
mod data;
use crate::{
    core::pool::{Handle, Pool, WhenFull},
    render::Camera,
};
pub use data::Effect;
use data::{Blend, Emission, Shape};
use glam::{Quat, Vec3, Vec4};
use std::sync::Arc;
pub const CAPACITY: usize = 4096;
pub const MAX_EMITTERS: usize = 64;
const DT: f32 = 1. / 60.;

// A periodic parabola avoids three transcendental calls per turbulent particle.
fn wave(radians: f32) -> f32 {
    let t = radians * std::f32::consts::FRAC_1_PI;
    let x = t - 2. * ((t + 1.) * 0.5).floor();
    4. * x * (1. - x.abs())
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Instance {
    pub position: [f32; 3],
    pub size: f32,
    pub rotation: f32,
    pub colour: [u8; 4],
    pub layer: u32,
}
pub struct Batches<'a> {
    pub alpha: &'a [Instance],
    pub additive: &'a [Instance],
}
pub type Id<'a> = Handle<Emitter<'a>>;
/// The effect an emitter plays: borrowed, or shared by an owner that cannot lend it.
#[derive(Clone)]
pub enum EffectRef<'a> {
    Borrowed(&'a Effect),
    Shared(Arc<Effect>),
}
impl std::ops::Deref for EffectRef<'_> {
    type Target = Effect;
    fn deref(&self) -> &Effect {
        match self {
            Self::Borrowed(e) => e,
            Self::Shared(e) => e,
        }
    }
}
impl<'a> From<&'a Effect> for EffectRef<'a> {
    fn from(e: &'a Effect) -> Self {
        Self::Borrowed(e)
    }
}
impl From<Arc<Effect>> for EffectRef<'_> {
    fn from(e: Arc<Effect>) -> Self {
        Self::Shared(e)
    }
}
/// What the simulation needs to know about whoever looks. A `Vec3` is the eye alone: emitters
/// then sleep by distance only. A camera also puts those outside its view to sleep.
#[derive(Clone, Copy)]
pub struct Viewer<'c> {
    pub eye: Vec3,
    pub frustum: Option<&'c Camera>,
}
impl From<Vec3> for Viewer<'_> {
    fn from(eye: Vec3) -> Self {
        Self { eye, frustum: None }
    }
}
impl<'c> From<&'c Camera> for Viewer<'c> {
    fn from(camera: &'c Camera) -> Self {
        Self { eye: camera.eye, frustum: Some(camera) }
    }
}
pub struct Emitter<'a> {
    effect: EffectRef<'a>,
    pos: Vec3,
    last: Vec3,
    rng: u64,
    remainder: u64,
    count: usize,
    sleeping: bool,
    fired: bool,
    distance: f32,
}
impl Emitter<'_> {
    fn random(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.rng >> 40) as f32 / 16777216.
    }
    fn sample(&mut self, [a, b]: [f32; 2]) -> f32 {
        a + (b - a) * self.random()
    }
    fn unit(&mut self, min: f32) -> Vec3 {
        let y = self.sample([min, 1.]);
        let r = (1. - y * y).sqrt();
        let (s, c) = (self.random() * std::f32::consts::TAU).sin_cos();
        Vec3::new(r * c, y, r * s)
    }
}
pub struct Particles<'a> {
    emitters: Pool<Emitter<'a>>,
    order: Vec<Id<'a>>,
    owner: Vec<Id<'a>>,
    pos: Vec<Vec3>,
    prev: Vec<Vec3>,
    vel: Vec<Vec3>,
    age: Vec<u32>,
    life: Vec<u32>,
    angle: Vec<f32>,
    spin: Vec<f32>,
    keys: Vec<u64>,
    staging: Vec<Instance>,
    output: Vec<Instance>,
    skipped: u64,
    tick: u32,
}
impl Default for Particles<'_> {
    fn default() -> Self {
        Self {
            emitters: Pool::new(MAX_EMITTERS, WhenFull::Reject),
            order: Vec::with_capacity(MAX_EMITTERS),
            owner: Vec::with_capacity(CAPACITY),
            pos: Vec::with_capacity(CAPACITY),
            prev: Vec::with_capacity(CAPACITY),
            vel: Vec::with_capacity(CAPACITY),
            age: Vec::with_capacity(CAPACITY),
            life: Vec::with_capacity(CAPACITY),
            angle: Vec::with_capacity(CAPACITY),
            spin: Vec::with_capacity(CAPACITY),
            keys: Vec::with_capacity(CAPACITY),
            staging: vec![Instance::default(); CAPACITY],
            output: vec![Instance::default(); CAPACITY],
            skipped: 0,
            tick: 0,
        }
    }
}
impl<'a> Particles<'a> {
    pub fn start(&mut self, effect: impl Into<EffectRef<'a>>, pos: Vec3, seed: u64) -> Option<Id<'a>> {
        self.emitters.spawn(Emitter {
            effect: effect.into(),
            pos,
            last: pos,
            rng: seed,
            remainder: 0,
            count: 0,
            sleeping: false,
            fired: false,
            distance: 0.,
        })
    }
    pub fn follow(&mut self, id: Id<'a>, pos: Vec3) -> bool {
        let Some(e) = self.emitters.get_mut(id) else { return false };
        e.pos = pos;
        true
    }
    pub fn stop(&mut self, id: Id<'a>) -> bool {
        if self.emitters.despawn(id).is_none() {
            return false;
        }
        for i in (0..self.live()).rev() {
            if self.owner[i] == id {
                self.remove(i)
            }
        }
        true
    }
    pub fn live(&self) -> usize {
        self.owner.len()
    }
    pub fn skipped(&self) -> u64 {
        self.skipped
    }
    fn remove(&mut self, i: usize) {
        self.owner.swap_remove(i);
        self.pos.swap_remove(i);
        self.prev.swap_remove(i);
        self.vel.swap_remove(i);
        self.age.swap_remove(i);
        self.life.swap_remove(i);
        self.angle.swap_remove(i);
        self.spin.swap_remove(i);
    }
    pub fn step<'c>(&mut self, viewer: impl Into<Viewer<'c>>) {
        let cam = viewer.into();
        if self.emitters.is_empty() {
            return;
        }
        self.tick = self.tick.wrapping_add(1);
        self.order.clear();
        for (id, e) in self.emitters.iter_mut() {
            let f = &e.effect;
            if matches!(f.shape, Shape::Weather(_)) {
                e.pos = cam.eye
            }
            e.distance = e.pos.distance(cam.eye);
            let hidden = e.distance >= f.fade[1] || cam.frustum.is_some_and(|c| !c.sphere_visible(e.pos, f.radius));
            if hidden {
                e.sleeping = true;
                e.last = e.pos;
                // An unseen one-shot must not fire late when the player turns.
                e.fired = true;
            } else {
                self.order.push(id)
            }
        }
        let phase = (self.tick % 3600) as f32 * (std::f32::consts::TAU / 120.);
        for i in (0..self.live()).rev() {
            let e = self.emitters.get_mut(self.owner[i]).unwrap();
            let f = &e.effect;
            self.age[i] += 1;
            if e.sleeping || self.age[i] >= self.life[i] {
                e.count -= 1;
                self.remove(i);
                continue;
            }
            let p = self.pos[i];
            self.prev[i] = p;
            let v = &mut self.vel[i];
            if f.floor.is_some_and(|h| p.y <= h && v.y <= 0.) {
                continue;
            }
            let mut a = Vec3::from(f.wind) + Vec3::Y * f.gravity;
            if f.curl != 0. {
                // Cross-axis waves: each component independent of its own axis.
                a += Vec3::new(
                    wave(p.y * 8. + phase),
                    wave(p.z * 5. - phase + std::f32::consts::FRAC_PI_2) * 0.25,
                    wave(p.x * 6. + phase + std::f32::consts::FRAC_PI_2),
                ) * f.curl;
            }
            *v = (*v + a * DT) / (1. + f.drag * DT);
            let mut next = p + *v * DT;
            if let Shape::Weather(half) = f.shape {
                let h = Vec3::from(half);
                let d = next - cam.eye;
                if d.abs().cmpgt(h).any() {
                    let shift = ((d + h) / (h * 2.)).floor() * (h * 2.);
                    next -= shift;
                    self.prev[i] -= shift;
                }
            }
            if let Some(y) = f.floor
                && next.y <= y
            {
                next.y = y;
                *v = Vec3::ZERO;
            }
            self.pos[i] = next;
        }
        let pool = &self.emitters;
        self.order.sort_unstable_by(|&a, &b| {
            let (x, y) = (pool.get(a).unwrap(), pool.get(b).unwrap());
            y.effect.priority.cmp(&x.effect.priority).then_with(|| x.distance.total_cmp(&y.distance))
        });
        for j in 0..self.order.len() {
            let id = self.order[j];
            let e = self.emitters.get_mut(id).unwrap();
            // A handle of its own: the emitter's random numbers need it mutably.
            let f = e.effect.clone();
            let weather = matches!(f.shape, Shape::Weather(_));
            let warm = e.sleeping;
            let n = match f.emission {
                Emission::Burst(n) if weather => (n as usize).saturating_sub(e.count),
                Emission::Burst(n) if !e.fired => n as usize,
                Emission::Burst(_) => 0,
                Emission::Rate(rate) => {
                    e.remainder += u64::from(rate);
                    let n = e.remainder / 60;
                    e.remainder %= 60;
                    if warm { (rate as f32 * (f.life[0] + f.life[1]) * 0.5).round() as usize } else { n as usize }
                }
            };
            let take = n.min(CAPACITY - self.owner.len());
            self.skipped = self.skipped.saturating_add((n - take) as u64);
            let axis = Vec3::from(f.direction).normalize();
            for k in 0..take {
                let mut p = e.last.lerp(e.pos, (k + 1) as f32 / take as f32);
                let mut dir = axis;
                match f.shape {
                    Shape::Point => {}
                    Shape::Sphere(r) => p += e.unit(-1.) * r * e.random().cbrt(),
                    Shape::Cone(a) => dir = Quat::from_rotation_arc(Vec3::Y, axis) * e.unit(a.cos()),
                    Shape::Box(h) | Shape::Weather(h) => {
                        if weather {
                            p = cam.eye
                        }
                        p += Vec3::from(h) * (Vec3::new(e.random(), e.random(), e.random()) * 2. - Vec3::ONE)
                    }
                }
                let mut v = dir * e.sample(f.speed);
                let life = (e.sample(f.life) * 60.).round().max(1.) as u32;
                let age = if warm || weather { (e.random() * life as f32) as u32 } else { 0 };
                if warm && !weather {
                    let t = age as f32 * DT;
                    let a = Vec3::from(f.wind) + Vec3::Y * f.gravity;
                    p += (v + a * (0.5 * t)) * t / (1. + 0.5 * f.drag * t);
                    v = (v + a * t) / (1. + f.drag * t);
                }
                if let Some(y) = f.floor {
                    p.y = p.y.max(y)
                }
                self.owner.push(id);
                self.pos.push(p);
                self.prev.push(p);
                self.vel.push(v);
                self.age.push(age);
                self.life.push(life);
                self.angle.push(e.sample(f.rotation));
                self.spin.push(e.sample(f.spin));
                e.count += 1;
            }
            e.last = e.pos;
            e.sleeping = false;
            e.fired = true;
        }
        self.emitters.retain(|_, e| {
            e.count != 0
                || matches!(e.effect.emission, Emission::Rate(_))
                || matches!(e.effect.shape, Shape::Weather(_))
        });
    }
    pub fn pack(&mut self, cam: &Camera, alpha: f32) -> Batches<'_> {
        let t = alpha.clamp(0., 1.);
        self.keys.clear();
        let mut end = self.live();
        for (i, &id) in self.owner.iter().enumerate() {
            let f = &self.emitters.get(id).unwrap().effect;
            let p = self.prev[i].lerp(self.pos[i], t);
            let q = self.instance(i, p, cam, t, f);
            if matches!(f.blend, Blend::Alpha) {
                self.staging[i] = q;
                let z = (p - cam.eye).dot(cam.forward);
                let bits = z.to_bits();
                let key = if z.is_sign_negative() { bits } else { !bits };
                self.keys.push((u64::from(key) << 32) | i as u64);
            } else {
                end -= 1;
                self.output[end] = q
            }
        }
        // Sort small depth/index keys, then gather complete instances in one pass.
        self.keys.sort_unstable();
        for (j, &key) in self.keys.iter().enumerate() {
            let i = key as u32 as usize;
            self.output[j] = self.staging[i]
        }
        // Restore insertion order of the unsorted additive tail.
        self.output[end..self.owner.len()].reverse();
        let (alpha, additive) = self.output[..self.owner.len()].split_at(end);
        Batches { alpha, additive }
    }
    fn instance(&self, i: usize, p: Vec3, cam: &Camera, t: f32, f: &Effect) -> Instance {
        let age = (self.age[i] as f32 - 1. + t).max(0.);
        let u = age / self.life[i] as f32;
        let size = sample(&f.size, u, |a, b, t| a + (b - a) * t);
        let mut colour = sample(&f.colour, u, |a, b, t| Vec4::from(a).lerp(b.into(), t).to_array());
        colour[3] *= ((f.fade[1] - p.distance(cam.eye)) / (f.fade[1] - f.fade[0])).clamp(0., 1.);
        Instance {
            position: p.into(),
            size,
            rotation: self.angle[i] + self.spin[i] * age * DT,
            colour: colour.map(|c| (c * 255. + 0.5) as u8),
            layer: f.layer as u32 + (u * f.frames as f32) as u32,
        }
    }
}
fn sample<T: Copy>(keys: &[(f32, T)], t: f32, lerp: impl Fn(T, T, f32) -> T) -> T {
    let mut a = keys[0];
    for &b in &keys[1..] {
        if t <= b.0 {
            return lerp(a.1, b.1, ((t - a.0) / (b.0 - a.0)).max(0.));
        }
        a = b
    }
    a.1
}

#[cfg(test)]
mod tests;
