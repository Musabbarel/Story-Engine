//! The lighting section of a package: unpacked on the loader thread, then handed out with the level.

use glam::{UVec3, Vec2, Vec3};

use crate::package::lighting::{ENV, SKY, SKY_HEIGHT, SKY_WIDTH, layers, probes};
use crate::package::{NONE, Package, ZoneRec};
use crate::render::alloc::GpuImage;
use crate::render::light::{Environment, MAX_LIGHTMAP_LAYERS, MAX_LIGHTMAP_PAGES, Probe, ProbeGrid, Sky};
use crate::render::light::{from_rgb9e5, rgb9e5};
use crate::render::resource::{
    CubemapHandle, LightmapHandle, ResourceStore, SkyTextureHandle, average_hdr, build_mips,
};
use crate::render::submit::Baked;

/// Baked light of a level (docs/ai/baking.md). Call `apply` every frame before drawing.
pub struct LevelLight {
    pub lightmap: LightmapHandle,
    pub sky: SkyTextureHandle,
    /// By page of the lightmap.
    zones: Vec<Zone>,
}

struct Zone {
    /// Name of the light layers 1 and 2.
    switches: [Option<String>; 2],
    intensity: [f32; MAX_LIGHTMAP_LAYERS],
    reflection: Option<CubemapHandle>,
    origin: Vec3,
    spacing: f32,
    counts: UVec3,
    /// One grid per light layer, and their sum at the present brightness.
    layers: Vec<Vec<Probe>>,
    mixed: Vec<Probe>,
}

impl Zone {
    fn grid(&self) -> ProbeGrid<'_> {
        let spacing = Vec3::splat(self.spacing);
        ProbeGrid { origin: self.origin, spacing, counts: self.counts, probes: &self.mixed }
    }

    /// Meters from a point to the box around the probes.
    fn distance(&self, p: Vec3) -> f32 {
        let end = self.origin + (self.counts - 1).as_vec3() * self.spacing;
        p.distance(p.clamp(self.origin, end))
    }

    fn mix(&mut self) {
        for (i, out) in self.mixed.iter_mut().enumerate() {
            *out = std::array::from_fn(|side| {
                let lit = self.layers.iter().zip(self.intensity).map(|(l, v)| from_rgb9e5(l[i][side]) * v);
                rgb9e5(lit.sum())
            });
        }
    }
}

impl LevelLight {
    /// Sets lightmap, its brightness, sky and the mirror image of the zone around `eye`. Everything else in `env`
    /// stays, but a sky of your own is replaced: moon and stars are in the baked one.
    pub fn apply(&self, env: &mut Environment, eye: Vec3) {
        env.lightmap = Some(self.lightmap);
        let zones = env.lightmap_zones.insert([[0.0; MAX_LIGHTMAP_LAYERS]; MAX_LIGHTMAP_PAGES]);
        zones.iter_mut().zip(&self.zones).for_each(|(out, z)| *out = z.intensity);
        let horizon = env.sky.map_or(env.background, |s| s.horizon);
        env.sky = Some(Sky { zenith: horizon, horizon, texture: Some(self.sky), stars: 0.0, moon: None });
        env.reflection = self.nearest(eye).reflection;
    }

    fn nearest(&self, p: Vec3) -> &Zone {
        let by_distance = |a: &&Zone, b: &&Zone| a.distance(p).total_cmp(&b.distance(p));
        self.zones.iter().min_by(by_distance).expect("made with at least one zone")
    }

    /// Probes of the zone around `position`, for moving objects and `Renderer::set_particle_probes`.
    pub fn probes(&self, position: Vec3) -> ProbeGrid<'_> {
        self.nearest(position).grid()
    }

    /// `DrawItem::baked` for something that moves.
    pub fn sample(&self, position: Vec3) -> Baked {
        Baked::Probe(self.probes(position).sample(position))
    }

    /// Dims all light with this `light_layer` name: 0 = off, 1 = as baked. `false` when there is none. Takes about
    /// a microsecond per ten probes, so call it on a change only.
    pub fn set_switch(&mut self, name: &str, brightness: f32) -> bool {
        let mut found = false;
        for z in &mut self.zones {
            let Some(i) = z.switches.iter().position(|s| s.as_deref() == Some(name)) else { continue };
            z.intensity[i + 1] = brightness.max(0.0);
            z.mix();
            found = true;
        }
        found
    }

    /// Makes the handles stale and gives out their images.
    pub(crate) fn take_images(&self, resources: &mut ResourceStore) -> impl Iterator<Item = GpuImage> {
        let map = resources.lightmaps.despawn(self.lightmap).map(|l| (l.color, l.direction));
        let (color, direction) = map.map_or((None, None), |(c, d)| (Some(c), d));
        let sky = resources.skies.despawn(self.sky).map(|s| s.0);
        let mut cubes: [Option<GpuImage>; MAX_ZONES] = Default::default();
        for (out, z) in cubes.iter_mut().zip(&self.zones) {
            *out = z.reflection.and_then(|c| resources.cubemaps.despawn(c)).map(|c| c.0);
        }
        [color, direction, sky].into_iter().chain(cubes).flatten()
    }

    /// Names that `set_switch` knows.
    pub fn switches(&self) -> impl Iterator<Item = &str> {
        self.zones.iter().flat_map(|z| &z.switches).flatten().map(String::as_str)
    }
}

/// Pixels of one image to upload; all of them `u32` texels, every array layer with its mips one after the other.
pub(crate) struct LightImage {
    pub size: (u32, u32),
    pub mips: u32,
    pub layers: u32,
    pub texels: Vec<u32>,
}

/// Everything of the section that needs no GPU.
pub(crate) struct PreparedLight {
    pub zones: PreparedZones,
    pub color: LightImage,
    pub direction: LightImage,
    pub sky: LightImage,
    /// One per zone.
    pub cubes: Vec<LightImage>,
    pub pages: u32,
    pub light_layers: u32,
}

pub(crate) struct PreparedZones(Vec<Zone>);

impl PreparedZones {
    pub fn finish(
        mut self,
        lightmap: LightmapHandle,
        sky: SkyTextureHandle,
        cubes: impl Iterator<Item = CubemapHandle>,
    ) -> LevelLight {
        self.0.iter_mut().zip(cubes).for_each(|(z, cube)| z.reflection = Some(cube));
        LevelLight { lightmap, sky, zones: self.0 }
    }
}

/// Image with a full mip chain for each of `layers` layers.
fn with_mips(size: (u32, u32), layers: u32, texels: &[u32]) -> LightImage {
    let mut out = Vec::with_capacity(texels.len() * 4 / 3 + 16);
    let mut mips = 0;
    for layer in texels.chunks_exact((size.0 * size.1) as usize) {
        let (chain, regions) = build_mips(size.0, size.1, 1, layer, Some(average_hdr));
        out.extend(chain);
        mips = regions.len() as u32;
    }
    LightImage { size, mips, layers, texels: out }
}

/// `None` without baked light. Zones become pages of one lightmap as large as the largest of them. The caller made
/// sure that there are not too many.
pub(crate) fn prepare(p: &Package) -> Option<PreparedLight> {
    let side = p.lighting.iter().map(|z| z.side).max()?;
    let light_layers = p.lighting.iter().map(layers).max()?;
    let pages = p.lighting.len();
    let page = (side * side) as usize;
    let blank = || vec![0u32; page * pages * light_layers];
    let (mut color, mut direction) = (blank(), blank());
    let (mut zones, mut cubes) = (Vec::new(), Vec::new());
    for (at, z) in p.lighting.iter().enumerate() {
        // Order in the file: sky, cube, color of all layers, direction of all layers, probes of all layers.
        let data = &p.light_data[z.offset as usize..];
        let (own, texels) = (z.side as usize, (z.side * z.side) as usize);
        for layer in 0..layers(z) {
            let to = (at + layer * pages) * page;
            for (out, first) in [(&mut color, ENV), (&mut direction, ENV + layers(z) * texels)] {
                let from = &data[first + layer * texels..][..texels];
                for (row, line) in from.chunks_exact(own).enumerate() {
                    out[to + row * side as usize..][..own].copy_from_slice(line);
                }
            }
        }
        cubes.push(with_mips((16, 16), 6, &data[SKY..ENV]));
        zones.push(zone(p, z, &data[ENV + 2 * layers(z) * texels..]));
    }
    let sky =
        with_mips((SKY_WIDTH as u32, SKY_HEIGHT as u32), 1, &p.light_data[p.lighting[0].offset as usize..][..SKY]);
    let map = |texels| LightImage { size: (side, side), mips: 1, layers: (pages * light_layers) as u32, texels };
    Some(PreparedLight {
        zones: PreparedZones(zones),
        color: map(color),
        direction: map(direction),
        sky,
        cubes,
        pages: pages as u32,
        light_layers: light_layers as u32,
    })
}

fn zone(p: &Package, z: &ZoneRec, data: &[u32]) -> Zone {
    let grids = data.as_chunks::<6>().0.chunks_exact(probes(z)).take(layers(z));
    let name = |n: u32| (n != NONE).then(|| p.name(n).to_owned());
    let mut zone = Zone {
        switches: z.switches.map(name),
        intensity: [1.0; MAX_LIGHTMAP_LAYERS],
        reflection: None,
        origin: z.origin.into(),
        spacing: z.spacing,
        counts: z.counts.into(),
        layers: grids.map(<[Probe]>::to_vec).collect(),
        mixed: vec![[0; 6]; probes(z)],
    };
    zone.mix();
    zone
}

/// Where each instance of the package finds its light: static ones of a lit zone in the lightmap.
pub(crate) fn places(p: &Package) -> Vec<Baked> {
    let side = p.lighting.iter().map(|z| z.side).max().unwrap_or(1);
    // As in the baker: what moves or breaks has no place in the lightmap. Nodes are parent-first.
    let mut loose = vec![false; p.nodes.len()];
    p.channels.iter().for_each(|c| loose[c.node as usize] = true);
    for i in 0..p.nodes.len() {
        let parent = p.nodes[i].parent;
        loose[i] |= parent != NONE && loose[parent as usize];
    }
    p.breakables.iter().for_each(|b| loose[b.node as usize] = true);
    let place = |i: &crate::package::InstanceRec| {
        let fixed = i.flags & 1 != 0 && !loose[i.node as usize] && p.meshes[i.mesh as usize].skin == NONE;
        let page = p.lighting.iter().position(|z| z.zone == i.zone).filter(|_| fixed)?;
        let scale = Vec2::splat(p.lighting[page].side as f32 / side as f32);
        Some(Baked::Lightmap { page: page as u32, scale, offset: Vec2::ZERO })
    };
    p.instances.iter().map(|i| place(i).unwrap_or_default()).collect()
}

pub(crate) const MAX_ZONES: usize = MAX_LIGHTMAP_PAGES;
