//! Particles on their way to the GPU: light for each, and their order among the glass.

use glam::{IVec3, UVec3, Vec3};

use crate::particles::{CAPACITY, Instance};
use crate::render::ParticleLayer;
use crate::render::light::{Environment, Light, MAX_LIGHTS, ProbeGrid, blend, from_rgb9e5, rgb9e5};
use crate::render::submit::{Batch, Camera, far_first};

/// Read by shaders/particle.vert.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct GpuParticle {
    instance: Instance,
    /// `rgb9e5`
    light: u32,
}
const _: () = assert!(size_of::<GpuParticle>() == 32);

/// In `Instance::layer`, whose upper half is free.
const ADDS_LIGHT: u32 = 1 << 31;

/// Particles in one cube of this size share their light, in meters.
const CELL: f32 = 0.5;

/// Copy of a probe grid with the mean of the six sides, which is all that a round puff needs.
pub(crate) struct ParticleProbes {
    origin: Vec3,
    spacing: Vec3,
    counts: UVec3,
    colors: Vec<Vec3>,
}

impl ParticleProbes {
    pub fn new(grid: &ProbeGrid<'_>) -> Self {
        let colors = grid.probes.iter().map(|p| p.map(from_rgb9e5).into_iter().sum::<Vec3>() / 6.0).collect();
        Self { origin: grid.origin, spacing: grid.spacing, counts: grid.counts, colors }
    }

    /// Blends like `ProbeGrid::sample`.
    fn sample(&self, position: Vec3) -> Vec3 {
        blend(position, self.origin, self.spacing, self.counts, |i| self.colors[i])
    }
}

/// Light by cell. A cell that shares its place with another one is computed again.
struct Lights<'a> {
    known: [(IVec3, u32); 128],
    probes: Option<&'a ParticleProbes>,
    lamps: &'a [Option<Light>; MAX_LIGHTS],
    /// What reaches everything: the sun from all sides, and without probes the ambient light.
    base: Vec3,
}

impl<'a> Lights<'a> {
    fn new(env: &'a Environment, probes: Option<&'a ParticleProbes>) -> Self {
        let sun = env.sun.map_or(Vec3::ZERO, |s| s.color * FACING);
        let ambient = if probes.is_some() { Vec3::ZERO } else { (env.ambient_sky + env.ambient_ground) * 0.5 };
        Self { known: [(IVec3::MAX, 0); 128], probes, lamps: &env.lights, base: sun + ambient }
    }

    fn at(&mut self, position: Vec3) -> u32 {
        let cell = (position / CELL).floor().as_ivec3();
        let mixed = cell.x.wrapping_mul(73) ^ cell.y.wrapping_mul(179) ^ cell.z.wrapping_mul(283);
        let place = &mut self.known[(mixed & 127) as usize];
        if place.0 != cell {
            let center = (cell.as_vec3() + 0.5) * CELL;
            let baked = self.probes.map_or(Vec3::ZERO, |p| p.sample(center));
            *place =
                (cell, rgb9e5(self.base + baked + self.lamps.iter().flatten().map(|l| lamp(l, center)).sum::<Vec3>()));
        }
        place.1
    }
}

/// Mean of the cosine over all directions a puff faces.
const FACING: f32 = 0.25;

/// Same falloff as in shaders/forward.frag.
fn lamp(l: &Light, at: Vec3) -> Vec3 {
    let to = l.position - at;
    let (d2, x) = (to.length_squared(), to.length_squared() / (l.range * l.range));
    if x.is_nan() || x >= 1.0 {
        return Vec3::ZERO;
    }
    let cone = l.spot.map_or(1.0, |s| {
        let (inner, outer) = (s.inner.cos(), s.outer.cos());
        let cos = -to.normalize_or_zero().dot(s.direction.normalize_or_zero());
        ((cos - outer) / (inner - outer).max(1e-4)).clamp(0.0, 1.0)
    });
    // A puff is never closer to a lamp than about its cell allows to tell.
    l.color * ((1.0 - x * x).powi(2) / d2.max(CELL * CELL) * cone * cone * FACING)
}

/// Writes the particles of a frame and returns how many. With `glass` they are sorted far to near together, and each
/// piece of glass learns how many are behind it. `keys` is scratch space for `CAPACITY` items.
pub(crate) fn write(
    layer: &ParticleLayer<'_>,
    probes: Option<&ParticleProbes>,
    env: &Environment,
    camera: &Camera,
    glass: &mut [Batch],
    keys: &mut Vec<(u32, u32)>,
    out: &mut [GpuParticle],
) -> u32 {
    let (alpha, additive) = (layer.batches.alpha, layer.batches.additive);
    let count = (alpha.len() + additive.len()).min(CAPACITY);
    let mut lights = Lights::new(env, probes);
    let white = rgb9e5(Vec3::ONE);
    let mut particle = |i: usize| match alpha.get(i) {
        Some(p) => GpuParticle { instance: *p, light: lights.at(p.position.into()) },
        None => {
            let p = additive[i - alpha.len()];
            GpuParticle { instance: Instance { layer: p.layer | ADDS_LIGHT, ..p }, light: white }
        }
    };
    if glass.is_empty() {
        // The caller sorted them, and the order of added light does not matter.
        out.iter_mut().enumerate().take(count).for_each(|(i, to)| *to = particle(i));
        return count as u32;
    }
    keys.clear();
    keys.extend((0..count).map(|i| {
        let p = alpha.get(i).unwrap_or_else(|| &additive[i - alpha.len()]);
        (far_first((Vec3::from(p.position) - camera.eye).dot(camera.forward)), i as u32)
    }));
    keys.sort_unstable();
    out.iter_mut().zip(&*keys).for_each(|(to, key)| *to = particle(key.1 as usize));
    for b in glass {
        b.particles_before = keys.partition_point(|k| k.0 < far_first(b.depth)) as u32;
    }
    count as u32
}
