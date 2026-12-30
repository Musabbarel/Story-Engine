//! Fixed-step CPU particles. See docs/ai/particles.md.
mod data;
use crate::{
    core::pool::{Handle, Pool, WhenFull},
    render::Camera,
};
pub use data::Effect;
use data::{Blend, Emission, Shape};
use glam::{Quat, Vec3};
use std::{array::from_fn, f32::consts::FRAC_PI_2, ops::Range, sync::Arc};
pub const CAPACITY: usize = 4096;
pub const MAX_EMITTERS: usize = 64;
const DT: f32 = 1. / 60.;

/// Particles worked on at a time. Loops over blocks of plain floats are what the compiler
/// turns into vector code.
const BLOCK: usize = 64;
const INDEX_BITS: u32 = CAPACITY.ilog2();
type Block = [f32; BLOCK];

// A periodic parabola avoids three transcendental calls per turbulent particle.
#[inline(always)]
fn wave(radians: f32) -> f32 {
    let t = radians * std::f32::consts::FRAC_1_PI;
    let x = t - 2. * ((t + 1.) * 0.5).floor();
    4. * x * (1. - x.abs())
}

/// Integer part of a value in 0..2^23, whose sum with 2^23 has it in the low bits. The compiler
/// does not vectorise a saturating `as`.
#[inline(always)]
fn whole(v: f32) -> u32 {
    (v.floor() + 8388608.).to_bits() & 0x7F_FFFF
}

/// One field of every particle.
struct Column(Box<[f32; CAPACITY]>);
impl Default for Column {
    fn default() -> Self {
        Self(vec![0.; CAPACITY].try_into().unwrap())
    }
}
impl Column {
    #[inline(always)]
    fn gather(&self, list: &[u16], out: &mut Block) {
        if let Some(first) = row(list) {
            *out = *self.0[first..].first_chunk().unwrap()
        } else {
            for (o, &i) in out.iter_mut().zip(list) {
                *o = self.0[usize::from(i) % CAPACITY]
            }
        }
    }
    #[inline(always)]
    fn scatter(&mut self, list: &[u16], from: &Block) {
        if let Some(first) = row(list) {
            *self.0[first..].first_chunk_mut().unwrap() = *from
        } else {
            for (v, &i) in from.iter().zip(list) {
                self.0[usize::from(i) % CAPACITY] = *v
            }
        }
    }
}
/// First index of a full block of neighbours, which is copied whole.
#[inline(always)]
fn row(list: &[u16]) -> Option<usize> {
    let list: &[u16; BLOCK] = list.try_into().ok()?;
    let first = usize::from(list[0]);
    // The list ascends, so its ends tell.
    (usize::from(list[BLOCK - 1]) - first == BLOCK - 1).then_some(first)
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
/// Runs a method compiled for AVX2 when the CPU has it. It is the same source and Rust never
/// fuses or reorders float operations, so both builds give the same bits.
macro_rules! vectorised {
    ($this:ident.$method:ident($($arg:expr),*)) => {{
        #[cfg(target_arch = "x86_64")]
        if is_x86_feature_detected!("avx2") {
            #[target_feature(enable = "avx2")]
            fn wide<R>(run: impl FnOnce() -> R) -> R { run() }
            // SAFETY: the CPU has AVX2.
            unsafe { wide(#[inline(always)] || $this.$method($($arg),*)) }
        } else { $this.$method($($arg),*) }
        #[cfg(not(target_arch = "x86_64"))]
        $this.$method($($arg),*)
    }};
}
pub struct Particles<'a> {
    emitters: Pool<Emitter<'a>>,
    order: Vec<Id<'a>>,
    /// Emitter slot of each particle; its length is the live count.
    owner: Vec<u8>,
    pos: [Column; 3],
    prev: [Column; 3],
    vel: [Column; 3],
    // Whole steps, exact in f32 up to 2^24; a life is at most 216000 steps.
    age: Column,
    life: Column,
    angle: Column,
    spin: Column,
    /// Particle indices, those of one effect together and ascending.
    list: Vec<u16>,
    /// Sort key of each particle: ascending is back to front.
    depth: Box<[u32; CAPACITY]>,
    /// Leading depth bits above the particle index, for the alpha blended ones.
    keys: Box<[u32; CAPACITY]>,
    spare: Box<[u32; CAPACITY]>,
    /// Output index of each particle.
    place: Box<[u16; CAPACITY]>,
    output: Box<[Instance; CAPACITY]>,
    skipped: u64,
    tick: u32,
}
impl Default for Particles<'_> {
    fn default() -> Self {
        Self {
            emitters: Pool::new(MAX_EMITTERS, WhenFull::Reject),
            order: Vec::with_capacity(MAX_EMITTERS),
            owner: Vec::with_capacity(CAPACITY),
            pos: Default::default(),
            prev: Default::default(),
            vel: Default::default(),
            age: Default::default(),
            life: Default::default(),
            angle: Default::default(),
            spin: Default::default(),
            list: vec![0; CAPACITY],
            depth: vec![0; CAPACITY].try_into().unwrap(),
            keys: vec![0; CAPACITY].try_into().unwrap(),
            spare: vec![0; CAPACITY].try_into().unwrap(),
            place: vec![0; CAPACITY].try_into().unwrap(),
            output: vec![Instance::default(); CAPACITY].try_into().unwrap(),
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
            if usize::from(self.owner[i]) == id.slot() {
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
    fn columns(&mut self) -> impl Iterator<Item = &mut Column> {
        let Self { pos, prev, vel, age, life, angle, spin, .. } = self;
        pos.iter_mut().chain(prev).chain(vel).chain([age, life, angle, spin])
    }
    fn remove(&mut self, i: usize) {
        self.owner.swap_remove(i);
        let last = self.owner.len();
        for c in self.columns() {
            c.0[i] = c.0[last]
        }
    }
    pub fn step<'c>(&mut self, viewer: impl Into<Viewer<'c>>) {
        let cam = viewer.into();
        if self.emitters.is_empty() {
            return;
        }
        self.tick = self.tick.wrapping_add(1);
        self.order.clear();
        let mut asleep = [false; MAX_EMITTERS];
        for (id, e) in self.emitters.iter_mut() {
            let f = &e.effect;
            if matches!(f.shape, Shape::Weather(_)) {
                e.pos = cam.eye
            }
            e.distance = e.pos.distance(cam.eye);
            let hidden = e.distance >= f.fade[1] || cam.frustum.is_some_and(|c| !c.sphere_visible(e.pos, f.radius));
            if hidden {
                e.sleeping = true;
                asleep[id.slot()] = true;
                e.last = e.pos;
                // An unseen one-shot must not fire late when the player turns.
                e.fired = true;
            } else {
                self.order.push(id)
            }
        }
        let mut died = [0; MAX_EMITTERS];
        for first in (0..self.live()).step_by(BLOCK).rev() {
            let block = first..(first + BLOCK).min(self.live());
            let mut any = asleep.contains(&true);
            for (age, life) in self.age.0[block.clone()].iter_mut().zip(&self.life.0[block.clone()]) {
                *age += 1.;
                any |= *age >= *life;
            }
            // Deaths are rare: most blocks end here.
            for i in block.rev().filter(|_| any) {
                let slot = usize::from(self.owner[i]);
                if asleep[slot] || self.age.0[i] >= self.life.0[i] {
                    died[slot] += 1;
                    self.remove(i);
                }
            }
        }
        for (id, e) in self.emitters.iter_mut() {
            e.count -= died[id.slot()]
        }
        vectorised!(self.advance(cam.eye));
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
                let i = self.owner.len();
                self.owner.push(id.slot() as u8);
                for k in 0..3 {
                    self.pos[k].0[i] = p[k];
                    self.prev[k].0[i] = p[k];
                    self.vel[k].0[i] = v[k];
                }
                self.age.0[i] = age as f32;
                self.life.0[i] = life as f32;
                self.angle.0[i] = e.sample(f.rotation);
                self.spin.0[i] = e.sample(f.spin);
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
    /// Moves every particle by one step.
    #[inline(always)]
    fn advance(&mut self, eye: Vec3) {
        let phase = (self.tick % 3600) as f32 * (std::f32::consts::TAU / 120.);
        let [mut p, mut v, mut prev, mut next] = [[[0.; BLOCK]; 3]; 4];
        for (f, range) in group(&self.emitters, &self.owner, &mut self.list) {
            let push = Vec3::from(f.wind) + Vec3::Y * f.gravity;
            let drag = 1. + f.drag * DT;
            for list in self.list[range].chunks(BLOCK) {
                let n = lanes(list);
                for k in 0..3 {
                    self.pos[k].gather(list, &mut p[k]);
                    self.vel[k].gather(list, &mut v[k]);
                }
                let old = v;
                let mut a = push.to_array().map(|a| [a; BLOCK]);
                if f.curl != 0. {
                    // Cross-axis waves: each component independent of its own axis.
                    for i in 0..n {
                        a[0][i] += wave(p[1][i] * 8. + phase) * f.curl;
                        a[1][i] += wave(p[2][i] * 5. - phase + FRAC_PI_2) * 0.25 * f.curl;
                        a[2][i] += wave(p[0][i] * 6. + phase + FRAC_PI_2) * f.curl;
                    }
                }
                for k in 0..3 {
                    for i in 0..n {
                        v[k][i] = (v[k][i] + a[k][i] * DT) / drag;
                        next[k][i] = p[k][i] + v[k][i] * DT;
                        prev[k][i] = p[k][i];
                    }
                }
                if let Shape::Weather(h) = f.shape {
                    let mut out = [0u32; BLOCK];
                    for k in 0..3 {
                        for i in 0..n {
                            out[i] |= u32::from((next[k][i] - eye[k]).abs() > h[k])
                        }
                    }
                    for k in 0..3 {
                        for i in 0..n {
                            let shift = ((next[k][i] - eye[k] + h[k]) / (h[k] * 2.)).floor() * (h[k] * 2.);
                            let shift = if out[i] != 0 { shift } else { 0. };
                            next[k][i] -= shift;
                            prev[k][i] -= shift;
                        }
                    }
                }
                if let Some(y) = f.floor {
                    for i in 0..n {
                        let resting = (p[1][i] <= y) & (old[1][i] <= 0.);
                        let landing = next[1][i] <= y;
                        if landing {
                            next[1][i] = y
                        }
                        for k in 0..3 {
                            if landing {
                                v[k][i] = 0.
                            }
                            if resting {
                                v[k][i] = old[k][i];
                                next[k][i] = p[k][i];
                                prev[k][i] = p[k][i];
                            }
                        }
                    }
                }
                for k in 0..3 {
                    self.pos[k].scatter(list, &next[k]);
                    self.prev[k].scatter(list, &prev[k]);
                    self.vel[k].scatter(list, &v[k]);
                }
            }
        }
    }
    pub fn pack(&mut self, cam: &Camera, alpha: f32) -> Batches<'_> {
        let t = alpha.clamp(0., 1.);
        let split = vectorised!(self.place(cam, t));
        vectorised!(self.fill(cam, t));
        let (alpha, additive) = self.output[..self.owner.len()].split_at(split);
        Batches { alpha, additive }
    }
    /// Gives every particle its output index: alpha back to front, then additive in particle
    /// order. Returns the number of alpha ones.
    #[inline(always)]
    fn place(&mut self, cam: &Camera, t: f32) -> usize {
        let mut sorted = [false; MAX_EMITTERS];
        let mut split = 0;
        for (id, e) in self.emitters.iter().filter(|(_, e)| matches!(e.effect.blend, Blend::Alpha)) {
            sorted[id.slot()] = true;
            split += e.count;
        }
        let (eye, forward) = (cam.eye, cam.forward);
        let mix = |a: f32, b: f32| a * (1. - t) + b * t;
        let live = self.owner.len();
        let (p, old) = (from_fn(|k| &self.pos[k].0[..live]), from_fn(|k| &self.prev[k].0[..live]));
        let ([px, py, pz], [ox, oy, oz]): ([_; 3], [_; 3]) = (p, old);
        let (mut min, mut max) = (u32::MAX, 0);
        for (i, depth) in self.depth[..live].iter_mut().enumerate() {
            let z = (mix(ox[i], px[i]) - eye.x) * forward.x
                + (mix(oy[i], py[i]) - eye.y) * forward.y
                + (mix(oz[i], pz[i]) - eye.z) * forward.z;
            *depth = if z.is_sign_negative() { z.to_bits() } else { !z.to_bits() };
            min = min.min(*depth);
            max = max.max(*depth);
        }
        // Keys keep the 20 leading bits of the depth range in use, beside 12 bits of index.
        let shift = (32 - max.saturating_sub(min).leading_zeros()).saturating_sub(32 - INDEX_BITS);
        for (i, (key, depth)) in self.keys.iter_mut().zip(&self.depth[..live]).enumerate() {
            *key = (depth.wrapping_sub(min) >> shift) << INDEX_BITS | i as u32
        }
        if split < live {
            let mut found = 0;
            for (i, &slot) in self.owner.iter().enumerate() {
                // Written for additive ones too, then overwritten: cheaper than a branch.
                self.keys[found % CAPACITY] = self.keys[i % CAPACITY];
                self.place[i % CAPACITY] = (split + i - found) as u16;
                found += usize::from(sorted[usize::from(slot) % MAX_EMITTERS]);
            }
        }
        radix_sort(&mut self.keys, &mut self.spare, split);
        let index = |key: u32| key as usize % CAPACITY;
        // The few that share all leading bits get their full order here.
        for same in self.keys[..split].chunk_by_mut(|a, b| a >> INDEX_BITS == b >> INDEX_BITS) {
            if same.len() > 1 {
                same.sort_unstable_by_key(|&key| (self.depth[index(key)], key))
            }
        }
        for (j, &key) in self.keys[..split].iter().enumerate() {
            self.place[index(key)] = j as u16
        }
        split
    }
    #[inline(always)]
    fn fill(&mut self, cam: &Camera, t: f32) {
        let [mut p, mut old] = [[[0.; BLOCK]; 3]; 2];
        let [mut age, mut life, mut angle, mut spin, mut u, mut size, mut fade] = [[0.; BLOCK]; 7];
        let mut colour = [[0.; BLOCK]; 4];
        let [mut rgba, mut layer] = [[0u32; BLOCK]; 2];
        for (f, range) in group(&self.emitters, &self.owner, &mut self.list) {
            for list in self.list[range].chunks(BLOCK) {
                let n = lanes(list);
                for k in 0..3 {
                    self.pos[k].gather(list, &mut p[k]);
                    self.prev[k].gather(list, &mut old[k]);
                    for i in 0..n {
                        p[k][i] = old[k][i] * (1. - t) + p[k][i] * t
                    }
                }
                self.age.gather(list, &mut age);
                self.life.gather(list, &mut life);
                self.angle.gather(list, &mut angle);
                self.spin.gather(list, &mut spin);
                for i in 0..n {
                    age[i] = (age[i] - 1. + t).max(0.);
                    u[i] = age[i] / life[i];
                    angle[i] += spin[i] * age[i] * DT;
                    layer[i] = f.layer as u32 + whole(u[i] * f.frames as f32);
                    let d: [f32; 3] = from_fn(|k| p[k][i] - cam.eye[k]);
                    let distance = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    fade[i] = ((f.fade[1] - distance) / (f.fade[1] - f.fade[0])).clamp(0., 1.);
                }
                sample(&f.size, &u, &mut size, n, |&v| v, |a, b, t| a + (b - a) * t);
                for (c, out) in colour.iter_mut().enumerate() {
                    sample(&f.colour, &u, out, n, |k| k[c], |a, b, t| a * (1. - t) + b * t);
                }
                for i in 0..n {
                    colour[3][i] *= fade[i];
                    let byte = |c: usize| whole(colour[c][i] * 255. + 0.5);
                    rgba[i] = byte(0) | byte(1) << 8 | byte(2) << 16 | byte(3) << 24;
                }
                for (i, &particle) in list.iter().enumerate() {
                    self.output[usize::from(self.place[usize::from(particle) % CAPACITY]) % CAPACITY] = Instance {
                        position: [p[0][i], p[1][i], p[2][i]],
                        size: size[i],
                        rotation: angle[i],
                        colour: rgba[i].to_le_bytes(),
                        layer: layer[i],
                    }
                }
            }
        }
    }
}
/// Loop length for a block: whole vectors, so that no slow remainder is left. The spare
/// lanes hold leftovers and are never copied out.
#[inline(always)]
fn lanes(list: &[u16]) -> usize {
    list.len().next_multiple_of(8).min(BLOCK)
}
/// Lists the particles of each effect in use, so that four of one effect are at hand even when
/// deaths have mixed the emitters. Returns each effect with its range of `list`.
fn group<'e>(
    emitters: &'e Pool<Emitter<'_>>,
    owner: &[u8],
    list: &mut [u16],
) -> impl Iterator<Item = (&'e Effect, Range<usize>)> + use<'e> {
    let mut effects: [Option<&Effect>; MAX_EMITTERS] = [None; MAX_EMITTERS];
    let mut sizes = [0; MAX_EMITTERS];
    let mut of_slot = [0; MAX_EMITTERS];
    for (id, e) in emitters.iter().filter(|(_, e)| e.count > 0) {
        let g = effects.iter().position(|o| o.is_none_or(|o| std::ptr::eq(o, &*e.effect))).unwrap();
        effects[g] = Some(&*e.effect);
        sizes[g] += e.count;
        of_slot[id.slot()] = g;
    }
    let mut first = [0; MAX_EMITTERS];
    for g in 1..MAX_EMITTERS {
        first[g] = first[g - 1] + sizes[g - 1]
    }
    if sizes[0] == owner.len() {
        // One effect: nothing to separate.
        for (i, l) in list.iter_mut().enumerate() {
            *l = i as u16
        }
    } else {
        let mut next = first;
        for (i, &slot) in owner.iter().enumerate() {
            let n = &mut next[of_slot[usize::from(slot)]];
            list[*n] = i as u16;
            *n += 1;
        }
    }
    effects.into_iter().map_while(|e| e).zip(first.into_iter().zip(sizes).map(|(at, n)| at..at + n))
}
/// Value of a key curve at each age; constant before the first and after the last key.
#[inline(always)]
fn sample<K>(
    keys: &[(f32, K)],
    u: &Block,
    out: &mut Block,
    n: usize,
    of: impl Fn(&K) -> f32,
    lerp: impl Fn(f32, f32, f32) -> f32,
) {
    out.fill(of(&keys[keys.len() - 1].1));
    for k in keys.windows(2).rev() {
        let ((ta, a), (tb, b)) = (&k[0], &k[1]);
        let (a, b) = (of(a), of(b));
        for i in 0..n.min(BLOCK) {
            let v = lerp(a, b, ((u[i] - ta) / (tb - ta)).max(0.));
            out[i] = if u[i] <= *tb { v } else { out[i] };
        }
    }
}
/// Sorts by the bits above the particle index. Stable, so equal ones keep their order.
#[inline(always)]
fn radix_sort(keys: &mut Box<[u32; CAPACITY]>, spare: &mut Box<[u32; CAPACITY]>, len: usize) {
    const DIGIT: usize = 1 << ((32 - INDEX_BITS) / 2);
    let digit = |key: u32, shift: u32| (key >> shift) as usize % DIGIT;
    let shifts = [INDEX_BITS, INDEX_BITS + DIGIT.ilog2()];
    let mut next = [[0u32; DIGIT]; 2];
    for &key in &keys[..len] {
        next[0][digit(key, shifts[0])] += 1;
        next[1][digit(key, shifts[1])] += 1;
    }
    for (next, shift) in next.iter_mut().zip(shifts) {
        let mut sum = 0;
        for n in &mut *next {
            sum += std::mem::replace(n, sum)
        }
        for &key in &keys[..len] {
            let n = &mut next[digit(key, shift)];
            spare[*n as usize % CAPACITY] = key;
            *n += 1;
        }
        std::mem::swap(keys, spare);
    }
}

#[cfg(test)]
mod tests;
