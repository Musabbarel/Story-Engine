//! Lighting inputs of a frame: `Environment`, light picking per object, shadow view, light probes.

use glam::camera::rh::proj::vulkan::{orthographic, perspective};
use glam::camera::rh::view::look_to_mat4;
use glam::{Mat4, UVec3, Vec3, Vec4};

use crate::core::error::{self, EngineError};
use crate::render::mirror::MirrorView;
use crate::render::resource::{CubemapHandle, LightmapHandle, SkyTextureHandle};
use crate::render::submit::{Camera, frustum_planes, sphere_inside};

pub const MAX_LIGHTS: usize = 16;
/// Pages and separately dimmable parts of a lightmap.
pub const MAX_LIGHTMAP_PAGES: usize = 8;
pub const MAX_LIGHTMAP_LAYERS: usize = 3;
/// Lights that can reach one object at the same time.
pub const LIGHTS_PER_OBJECT: usize = 4;

/// Everything that lights a frame. `Copy`: change it freely every frame. Colors are linear RGB.
#[derive(Clone, Copy, Debug)]
pub struct Environment {
    /// Seconds. Drives wind, flow maps and custom shaders.
    pub time: f32,
    /// Shown where nothing is drawn, when there is no sky.
    pub background: Vec3,
    /// Light from above, for objects without baked light.
    pub ambient_sky: Vec3,
    /// Light from below, for objects without baked light.
    pub ambient_ground: Vec3,
    /// Moon or sun.
    pub sun: Option<Sun>,
    /// The index identifies the light (see `Shadow::Light`). `None` = off, costs nothing.
    pub lights: [Option<Light>; MAX_LIGHTS],
    pub shadow: Option<Shadow>,
    /// Baked light for `Baked::Lightmap` items.
    pub lightmap: Option<LightmapHandle>,
    /// Brightness of the two lightmap layers. 0 = off, costs nothing.
    pub lightmap_intensity: [f32; 2],
    /// Brightness by page and light layer, instead of `lightmap_intensity`. `LevelLight::apply` sets it.
    pub lightmap_zones: Option<[[f32; MAX_LIGHTMAP_LAYERS]; MAX_LIGHTMAP_PAGES]>,
    /// What `Reflective` materials mirror.
    pub reflection: Option<CubemapHandle>,
    pub sky: Option<Sky>,
    pub fog: Option<Fog>,
}

impl Default for Environment {
    /// Neutral light from above for looking at assets.
    fn default() -> Self {
        Self {
            time: 0.0,
            background: Vec3::new(0.012, 0.018, 0.032),
            ambient_sky: Vec3::splat(0.85),
            ambient_ground: Vec3::splat(0.28),
            sun: Some(Sun { direction: Vec3::new(1.0, 2.0, 1.0), color: Vec3::splat(0.35) }),
            lights: [None; MAX_LIGHTS],
            shadow: None,
            lightmap: None,
            lightmap_intensity: [1.0, 1.0],
            lightmap_zones: None,
            reflection: None,
            sky: None,
            fog: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Sun {
    /// Towards the sun; any length.
    pub direction: Vec3,
    pub color: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct Light {
    pub position: Vec3,
    /// Meters. The light is exactly 0 from here on.
    pub range: f32,
    /// Brightness on a surface 1 m away.
    pub color: Vec3,
    /// `None` = point light.
    pub spot: Option<Spot>,
}

#[derive(Clone, Copy, Debug)]
pub struct Spot {
    /// Where it shines; any length.
    pub direction: Vec3,
    /// Half angles in radians: full brightness inside `inner`, none outside `outer`.
    pub inner: f32,
    pub outer: f32,
}

/// The one light that casts a live shadow. Only items with `casts_shadow` appear in it.
#[derive(Clone, Copy, Debug)]
pub enum Shadow {
    /// Covers a ball of `radius` meters in front of the camera. Smaller = sharper.
    Sun { radius: f32, strength: f32 },
    /// A spot light of `Environment::lights`. No shadow while that light is `None`.
    Light { index: usize, strength: f32 },
}

#[derive(Clone, Copy, Debug)]
pub struct Sky {
    pub zenith: Vec3,
    pub horizon: Vec3,
    /// Replaces the gradient.
    pub texture: Option<SkyTextureHandle>,
    /// Star brightness, 0 = none.
    pub stars: f32,
    pub moon: Option<Moon>,
}

#[derive(Clone, Copy, Debug)]
pub struct Moon {
    /// Towards the moon; any length.
    pub direction: Vec3,
    pub color: Vec3,
    /// Radians. The real one is 0.0045; 0.03 reads well at 427x240.
    pub radius: f32,
}

/// Takes its color from the sky behind the object, or from `background` without a sky.
#[derive(Clone, Copy, Debug)]
pub struct Fog {
    /// Per meter at `height`. Light left after d meters: exp(-density * d).
    pub density: f32,
    /// How fast fog thins out upwards, per meter. 0 = same everywhere.
    pub falloff: f32,
    pub height: f32,
}

// ---------------------------------------------------------------- probes

/// Baked light at a point, seen from six sides: +x, -x, +y, -y, +z, -z. Each is `rgb9e5` and holds
/// the light a surface facing that way receives.
pub type Probe = [u32; 6];

/// Probes on a regular grid, x fastest, then y, then z. `probes.len()` is the product of `counts`.
#[derive(Clone, Copy, Debug)]
pub struct ProbeGrid<'a> {
    pub origin: Vec3,
    pub spacing: Vec3,
    pub counts: UVec3,
    pub probes: &'a [Probe],
}

impl ProbeGrid<'_> {
    /// Blends the 8 probes around `position`. Outside the grid the nearest border is used.
    pub fn sample(&self, position: Vec3) -> Probe {
        let sides = |i: usize| Sides(self.probes[i].map(from_rgb9e5));
        blend(position, self.origin, self.spacing, self.counts, sides).0.map(rgb9e5)
    }
}

#[derive(Clone, Copy, Default)]
struct Sides([Vec3; 6]);

impl std::ops::Mul<f32> for Sides {
    type Output = Self;
    fn mul(self, k: f32) -> Self {
        Self(self.0.map(|v| v * k))
    }
}

impl std::ops::Add for Sides {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + o.0[i]))
    }
}

/// Weighted sum of the 8 grid values around a position; `value` gets the position in the list, x fastest.
pub(crate) fn blend<T>(at: Vec3, origin: Vec3, spacing: Vec3, counts: UVec3, value: impl Fn(usize) -> T) -> T
where
    T: Default + std::ops::Mul<f32, Output = T> + std::ops::Add<Output = T>,
{
    let last = (counts - 1).as_vec3();
    let at = ((at - origin) / spacing).max(Vec3::ZERO).min(last);
    let (lo, f) = (at.floor(), at.fract());
    let hi = (lo + 1.0).min(last).as_uvec3();
    let lo = lo.as_uvec3();
    let mut sum = T::default();
    for corner in 0..8 {
        let pick = |i: u32, a: u32, b: u32, f: f32| if corner >> i & 1 == 1 { (b, f) } else { (a, 1.0 - f) };
        let ((x, wx), (y, wy), (z, wz)) =
            (pick(0, lo.x, hi.x, f.x), pick(1, lo.y, hi.y, f.y), pick(2, lo.z, hi.z, f.z));
        let weight = wx * wy * wz;
        if weight > 0.0 {
            sum = sum + value((x + counts.x * (y + counts.y * z)) as usize) * weight;
        }
    }
    sum
}

/// Packs a linear HDR color into 32 bits (`VK_FORMAT_E5B9G9R9_UFLOAT_PACK32`): the texel format of
/// lightmaps, cubemaps, sky textures and probes. Negative parts become 0, the maximum is 65408.
pub fn rgb9e5(color: Vec3) -> u32 {
    let c = color.max(Vec3::ZERO).min(Vec3::splat(65408.0));
    let max = c.max_element();
    if max < 1e-7 {
        return 0;
    }
    let mut exponent = (max.log2().floor() as i32).max(-16) + 16;
    if (max / (exponent as f32 - 24.0).exp2()).round() > 511.0 {
        exponent += 1;
    }
    let m = (c / (exponent as f32 - 24.0).exp2()).round();
    m.x as u32 | (m.y as u32) << 9 | (m.z as u32) << 18 | (exponent as u32) << 27
}

pub(crate) fn from_rgb9e5(v: u32) -> Vec3 {
    let m = Vec3::new((v & 511) as f32, (v >> 9 & 511) as f32, (v >> 18 & 511) as f32);
    m * ((v >> 27) as f32 - 24.0).exp2()
}

/// Texel of a lightmap direction map: where most of the baked light comes from, and how much of it
/// (0 = from everywhere, 1 = all from there).
pub fn light_direction(towards_light: Vec3, amount: f32) -> u32 {
    let d = towards_light.normalize_or_zero() * 0.5 + 0.5;
    u32::from_le_bytes([d.x, d.y, d.z, amount].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))
}

// ------------------------------------------------------------- picking

/// Bounds of an object for light picking.
pub(crate) struct Reach {
    /// World space sphere.
    pub center: Vec3,
    pub radius: f32,
    /// World to object space.
    pub to_object: Mat4,
    /// Object space box, and the smallest scale of the object, which turns distances back into meters.
    pub box_min: Vec3,
    pub box_max: Vec3,
    pub min_scale: f32,
    /// Meters that vertex movement adds.
    pub margin: f32,
}

impl Reach {
    /// At most the real distance; exact under uniform scale. The box fits long ground strips far better
    /// than the sphere would.
    fn distance(&self, p: Vec3) -> f32 {
        let p = self.to_object.transform_point3(p);
        (p.distance(p.clamp(self.box_min, self.box_max)) * self.min_scale - self.margin).max(0.0)
    }
}

/// Light that adds less than this is not worth a slot. Linear, before the surface color.
const LEAST_LIGHT: f32 = 0.003;

/// Picks the strongest lights for an object: (4 x 8 bit index, 4 x unorm8 weight).
///
/// A picked light is weighted by its lead over the best light left out. When two lights trade places
/// both are at weight 0, so nothing pops.
pub(crate) fn pick_lights(lights: &[Option<Light>; MAX_LIGHTS], object: &Reach) -> (u32, u32) {
    let mut best = [(0.0f32, 0u32); LIGHTS_PER_OBJECT + 1];
    for (i, light) in lights.iter().enumerate() {
        let Some(l) = light else { continue };
        let distance = object.distance(l.position);
        let x = distance / l.range;
        // NaN from a range of 0 counts as out of range.
        if x.is_nan() || x >= 1.0 {
            continue;
        }
        let mut score = l.color.max_element() * (1.0 - x * x * x * x).powi(2) / (distance * distance + 0.05);
        if let Some(s) = &l.spot
            && !sphere_in_cone(l.position, s, object.center, object.radius)
        {
            score = 0.0;
        }
        let mut entry = (score, i as u32);
        for slot in &mut best {
            if entry.0 > slot.0 {
                std::mem::swap(slot, &mut entry);
            }
        }
    }
    let left_out = best[LIGHTS_PER_OBJECT].0.max(LEAST_LIGHT);
    let (mut indices, mut weights) = (0, 0);
    for (i, &(score, index)) in best[..LIGHTS_PER_OBJECT].iter().enumerate() {
        if score > left_out {
            // Full weight at a 25% lead.
            let weight = ((score - left_out) / (0.25 * score)).min(1.0);
            indices |= index << (8 * i);
            weights |= ((weight * 255.0).round() as u32) << (8 * i);
        }
    }
    (indices, weights)
}

fn sphere_in_cone(apex: Vec3, spot: &Spot, center: Vec3, radius: f32) -> bool {
    let to = center - apex;
    let axis = spot.direction.normalize_or_zero();
    let along = to.dot(axis);
    let beside = (to.length_squared() - along * along).max(0.0).sqrt();
    // Signed distance to the cone surface, positive outside.
    let (sin, cos) = spot.outer.min(std::f32::consts::FRAC_PI_2).sin_cos();
    beside * cos - along * sin <= radius
}

// -------------------------------------------------------------- shadow

pub(crate) struct ShadowView {
    pub view_proj: Mat4,
    pub planes: [Vec4; 6],
    /// Meters to move a surface along its normal before the lookup.
    offset: f32,
    strength: f32,
    /// Index into the lights, -1 = sun.
    light: i32,
}

impl ShadowView {
    pub fn sees(&self, center: Vec3, radius: f32) -> bool {
        sphere_inside(&self.planes, center, radius)
    }
}

pub(crate) fn shadow_view(
    env: &Environment,
    camera: &Camera,
    map_size: u32,
) -> Result<Option<ShadowView>, EngineError> {
    let bad =
        |what: &str, limit: &str| Err(EngineError::new(error::INVALID_LIGHTING, "Environment::shadow", what, limit));
    let up_for = |d: Vec3| if d.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let (view_proj, offset, strength, light) = match env.shadow {
        None => return Ok(None),
        Some(Shadow::Sun { radius, strength }) => {
            let Some(dir) = env.sun.and_then(|s| s.direction.try_normalize()) else { return Ok(None) };
            if !(radius > 0.0 && radius.is_finite()) {
                return bad(&format!("radius {radius}"), "a radius above 0");
            }
            let view = look_to_mat4(Vec3::ZERO, -dir, up_for(dir));
            let texel = 2.0 * radius / map_size as f32;
            // Moves in whole texels, so edges do not crawl when the camera moves or turns.
            let c = (view.transform_point3(camera.eye + camera.forward * radius * 0.8) / texel).round() * texel;
            // Casters up to 60 m outside the ball, towards the sun, still count.
            let (near, far) = (-c.z - radius - 60.0, -c.z + radius);
            let (l, r, b, t) = (c.x - radius, c.x + radius, c.y - radius, c.y + radius);
            (orthographic(l, r, b, t, near, far) * view, 1.5 * texel, strength, -1)
        }
        Some(Shadow::Light { index, strength }) => {
            if index >= MAX_LIGHTS {
                return bad(&format!("light {index}"), "an index below 16");
            }
            let Some(l) = env.lights[index] else { return Ok(None) };
            let Some(spot) = l.spot else { return bad(&format!("light {index} is a point light"), "a spot light") };
            let Some(dir) = spot.direction.try_normalize() else { return Ok(None) };
            if !(spot.outer > 0.0 && spot.outer <= 1.4 && l.range > 0.0) {
                let what = format!("outer angle {}, range {}", spot.outer, l.range);
                return bad(&what, "outer angle above 0 and at most 1.4 rad, range above 0");
            }
            let view = look_to_mat4(l.position, dir, up_for(dir));
            let proj = perspective(2.0 * spot.outer, 1.0, (l.range * 0.005).max(0.03), l.range);
            let texel_half_way = spot.outer.tan() * l.range / map_size as f32;
            (proj * view, 1.5 * texel_half_way, strength, index as i32)
        }
    };
    let strength = strength.clamp(0.0, 1.0);
    let planes = frustum_planes(&view_proj);
    Ok((strength > 0.0).then_some(ShadowView { view_proj, planes, offset, strength, light }))
}

// ------------------------------------------------------------- uniforms

const S_FOG: u32 = 1;
const S_LIGHTMAP_DIRECTION: u32 = 2;
const S_REFLECTION: u32 = 4;
const S_SKY: u32 = 8;
const S_SKY_TEXTURE: u32 = 16;
const S_MIRROR: u32 = 32;
const S_IN_MIRROR: u32 = 64;

#[repr(C)]
#[derive(Clone, Copy)]
struct GpuLight {
    position: Vec3,
    inv_range2: f32,
    color: Vec3,
    spot_scale: f32,
    direction: Vec3,
    spot_offset: f32,
}

/// `Frame` in shaders/common.glsl, std140.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FrameUniform {
    view_proj: [f32; 16],
    shadow_view_proj: [f32; 16],
    held_view_proj: [f32; 16],
    depth: [f32; 4],
    eye: Vec3,
    time: f32,
    ray_right: [f32; 4],
    ray_down: [f32; 4],
    ray_forward: [f32; 4],
    ambient_sky: [f32; 4],
    ambient_ground: [f32; 4],
    sun_direction: Vec3,
    shadow_strength: f32,
    sun_color: Vec3,
    shadow_offset: f32,
    sky_zenith: Vec3,
    stars: f32,
    sky_horizon: Vec3,
    sky_max_lod: f32,
    moon_direction: Vec3,
    moon_cos: f32,
    moon_color: Vec3,
    reflection_max_lod: f32,
    fog: [f32; 3],
    shadow_light: i32,
    pad2: [u32; 2],
    lightmap_pages: u32,
    flags: u32,
    half_size: [f32; 2],
    particle_texture: u32,
    pad: u32,
    /// Plane of the mirror picture, normal towards the eye. In the picture itself: that plane.
    mirror_plane: [f32; 4],
    /// Part of the picture that was drawn, 0 to 1.
    mirror_rect: [f32; 4],
    lights: [GpuLight; MAX_LIGHTS],
    lightmap_intensity: [[f32; 4]; MAX_LIGHTMAP_PAGES],
}
const _: () = assert!(size_of::<FrameUniform>() == 480 + 48 * MAX_LIGHTS + 16 * MAX_LIGHTMAP_PAGES);

/// What `FrameUniform` needs to know about the textures of the frame.
#[derive(Clone, Copy, Default)]
pub(crate) struct EnvTextures {
    /// Array layers per light layer, and whether there is a direction map.
    pub lightmap: Option<(u32, bool)>,
    /// Light layers in the lightmap.
    pub lightmap_layers: u32,
    pub reflection_max_lod: Option<f32>,
    pub sky_max_lod: Option<f32>,
}

impl FrameUniform {
    pub fn new(
        env: &Environment,
        camera: &Camera,
        shadow: Option<&ShadowView>,
        textures: EnvTextures,
        internal: (u32, u32),
        particle_texture: u32,
    ) -> Self {
        let off = GpuLight {
            position: Vec3::ZERO,
            inv_range2: 0.0,
            color: Vec3::ZERO,
            spot_scale: 0.0,
            direction: Vec3::ZERO,
            spot_offset: 0.0,
        };
        let lights = env.lights.map(|l| {
            l.map_or(off, |l| {
                // scale * cos + offset: 0 at the outer angle, 1 at the inner. A point light is always 1.
                let (direction, spot_scale, spot_offset) = l.spot.map_or((Vec3::ZERO, 0.0, 1.0), |s| {
                    let outer = s.outer.cos();
                    let scale = 1.0 / (s.inner.cos() - outer).max(1e-4);
                    (s.direction.normalize_or_zero(), scale, -outer * scale)
                });
                let inv_range2 = 1.0 / (l.range * l.range);
                GpuLight { position: l.position, inv_range2, color: l.color, spot_scale, direction, spot_offset }
            })
        });
        let sun = env.sun.and_then(|s| Some((s.direction.try_normalize()?, s.color)));
        let (sun_direction, sun_color) = sun.unwrap_or((Vec3::Y, Vec3::ZERO));
        // Without a sky, fog fades to the background color.
        let sky = env.sky.unwrap_or(Sky {
            zenith: env.background,
            horizon: env.background,
            texture: None,
            stars: 0.0,
            moon: None,
        });
        let moon = sky.moon.and_then(|m| Some((m.direction.try_normalize()?, m.radius.cos(), m.color)));
        let (moon_direction, moon_cos, moon_color) = moon.unwrap_or((Vec3::Y, 2.0, Vec3::ZERO));
        let (lightmap_pages, has_direction) = textures.lightmap.unwrap_or((0, false));
        // Layers that the lightmap does not have must not be read.
        let [first, second] = env.lightmap_intensity;
        let lightmap_intensity = env
            .lightmap_zones
            .unwrap_or([[first, second, 1.0]; MAX_LIGHTMAP_PAGES])
            .map(|page| std::array::from_fn(|i| if i < textures.lightmap_layers as usize { page[i] } else { 0.0 }));
        let flag = |on: bool, bit: u32| if on { bit } else { 0 };
        let wide = |v: Vec3| v.extend(0.0).to_array();
        Self {
            view_proj: camera.view_proj.to_cols_array(),
            shadow_view_proj: shadow.map_or(Mat4::IDENTITY, |s| s.view_proj).to_cols_array(),
            held_view_proj: camera.held_view_proj.to_cols_array(),
            depth: camera.depth_to_meters(),
            eye: camera.eye,
            time: env.time,
            ray_right: wide(camera.ray_right),
            ray_down: wide(camera.ray_down),
            ray_forward: wide(camera.forward),
            ambient_sky: wide(env.ambient_sky),
            ambient_ground: wide(env.ambient_ground),
            sun_direction,
            shadow_strength: shadow.map_or(0.0, |s| s.strength),
            sun_color,
            shadow_offset: shadow.map_or(0.0, |s| s.offset),
            sky_zenith: sky.zenith,
            stars: sky.stars,
            sky_horizon: sky.horizon,
            sky_max_lod: textures.sky_max_lod.unwrap_or(0.0),
            moon_direction,
            moon_cos,
            moon_color,
            reflection_max_lod: textures.reflection_max_lod.unwrap_or(0.0),
            fog: env
                .fog
                .map_or([0.0; 3], |f| [f.density * (-f.falloff * (camera.eye.y - f.height)).exp(), f.falloff, 0.0]),
            // -2 matches neither the sun nor a light.
            shadow_light: shadow.map_or(-2, |s| s.light),
            pad2: [0; 2],
            lightmap_pages,
            flags: flag(env.fog.is_some(), S_FOG)
                | flag(has_direction, S_LIGHTMAP_DIRECTION)
                | flag(textures.reflection_max_lod.is_some(), S_REFLECTION)
                | flag(env.sky.is_some(), S_SKY)
                | flag(textures.sky_max_lod.is_some(), S_SKY_TEXTURE),
            half_size: [internal.0 as f32 / 2.0, internal.1 as f32 / 2.0],
            particle_texture,
            pad: 0,
            mirror_plane: [0.0; 4],
            mirror_rect: [0.0; 4],
            lights,
            lightmap_intensity,
        }
    }

    /// The frame has a mirror picture of `target` pixels.
    pub fn with_mirror(mut self, mirror: &MirrorView, target: (u32, u32)) -> Self {
        self.mirror_plane = mirror.plane.to_array();
        self.mirror_rect = mirror.lookup_rect(target);
        self.flags |= S_MIRROR;
        self
    }

    /// This is the frame of the picture; made with the camera of `mirror`.
    pub fn in_mirror(mut self, mirror: &MirrorView) -> Self {
        self.mirror_plane = mirror.plane.to_array();
        self.flags |= S_IN_MIRROR;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cube of half size `r`.
    fn cube(center: Vec3, r: f32) -> Reach {
        let to_object = Mat4::from_translation(-center);
        let (box_min, box_max) = (Vec3::splat(-r), Vec3::splat(r));
        Reach { center, radius: r * 1.8, to_object, box_min, box_max, min_scale: 1.0, margin: 0.0 }
    }

    fn point(x: f32, power: f32) -> Option<Light> {
        Some(Light { position: Vec3::new(x, 0.0, 0.0), range: 10.0, color: Vec3::splat(power), spot: None })
    }

    #[test]
    fn rgb9e5_round_trips_within_its_precision() {
        for c in [Vec3::ZERO, Vec3::ONE, Vec3::new(0.001, 0.5, 3.0), Vec3::new(511.6, 1.0, 0.0), Vec3::splat(6e4)] {
            let error = (from_rgb9e5(rgb9e5(c)) - c).abs().max_element();
            assert!(error <= c.max_element() / 256.0, "{c} is off by {error}");
        }
        assert_eq!(from_rgb9e5(rgb9e5(Vec3::splat(-1.0))), Vec3::ZERO);
        assert_eq!(from_rgb9e5(rgb9e5(Vec3::splat(1e9))), Vec3::splat(65408.0));
    }

    #[test]
    fn probes_blend_linearly_and_clamp_at_the_border() {
        let probes = [0.0, 1.0, 2.0, 3.0].map(|v| [rgb9e5(Vec3::splat(v)); 6]);
        let grid = ProbeGrid {
            origin: Vec3::new(10.0, 0.0, 0.0),
            spacing: Vec3::splat(2.0),
            counts: UVec3::new(2, 1, 2),
            probes: &probes,
        };
        let at = |x: f32, z: f32| from_rgb9e5(grid.sample(Vec3::new(x, 5.0, z))[3]).x;
        assert_eq!(at(10.0, 0.0), 0.0);
        assert!((at(11.0, 0.0) - 0.5).abs() < 0.01);
        assert!((at(11.0, 1.0) - 1.5).abs() < 0.01);
        assert_eq!((at(-50.0, -9.0), at(99.0, 99.0)), (0.0, 3.0));
    }

    #[test]
    fn picking_takes_the_strongest_four_and_ignores_what_cannot_reach() {
        let mut lights = [None; MAX_LIGHTS];
        for (i, l) in lights.iter_mut().enumerate().take(6) {
            *l = point(3.0, 1.0 + i as f32 * 4.0);
        }
        lights[9] = point(50.0, 1e6);
        let (indices, weights) = pick_lights(&lights, &cube(Vec3::ZERO, 1.0));
        assert_eq!(indices.to_le_bytes(), [5, 4, 3, 2]);
        assert_eq!(weights.to_le_bytes(), [255; 4]);
        assert_eq!(pick_lights(&[None; MAX_LIGHTS], &cube(Vec3::ZERO, 1.0)), (0, 0));
        // Exactly at the range: nothing.
        let mut one = [None; MAX_LIGHTS];
        one[0] = point(11.0, 1.0);
        assert_eq!(pick_lights(&one, &cube(Vec3::ZERO, 1.0)).1, 0);
        assert_ne!(pick_lights(&one, &cube(Vec3::X * 5.0, 1.0)).1, 0);
    }

    #[test]
    fn picked_light_changes_smoothly_while_an_object_walks_past_16_lights() {
        let lights: [_; MAX_LIGHTS] = std::array::from_fn(|i| point(i as f32 * 1.5, 1.0 + (i % 3) as f32));
        // Brightness per light at the object, with the falloff of the shader.
        let seen = |x: f32| {
            let mut out = [0.0f32; MAX_LIGHTS];
            let at = Vec3::new(x, 2.0, 0.0);
            let (indices, weights) = pick_lights(&lights, &cube(at, 0.5));
            for (i, w) in indices.to_le_bytes().into_iter().zip(weights.to_le_bytes()) {
                let l = lights[i as usize].unwrap();
                let d2 = l.position.distance_squared(at);
                out[i as usize] += f32::from(w) / 255.0 * l.color.x / (d2 + 0.05);
            }
            out
        };
        let mut before = seen(0.0);
        for step in 1..24_000 {
            let now = seen(step as f32 * 0.001);
            for (i, (a, b)) in before.iter().zip(&now).enumerate() {
                assert!((a - b).abs() < 0.01, "light {i} jumps from {a} to {b} at step {step}");
            }
            before = now;
        }
    }

    #[test]
    fn distance_to_an_object_uses_its_box() {
        // A strip of 20 x 0.2 x 2 m: 10 x 0.1 x 1 half size, scaled up from a unit cube and turned.
        let half = Vec3::new(10.0, 0.1, 1.0);
        let m = Mat4::from_scale_rotation_translation(half, glam::Quat::from_rotation_y(0.5), Vec3::Y);
        let strip = Reach { to_object: m.inverse(), min_scale: 0.1, ..cube(Vec3::ZERO, 1.0) };
        let uniform = Mat4::from_scale(Vec3::splat(2.0));
        let doubled = Reach { to_object: uniform.inverse(), min_scale: 2.0, ..cube(Vec3::ZERO, 1.0) };
        assert!((doubled.distance(Vec3::X * 5.0) - 3.0).abs() < 1e-5);
        assert_eq!(doubled.distance(Vec3::X), 0.0);
        for p in [Vec3::new(0.0, 3.0, 0.0), Vec3::new(12.0, 1.0, -6.0), Vec3::new(1.0, 1.0, 4.0)] {
            // The true distance, by brute force over the surface.
            let real = (0..=40_000)
                .map(|i| Vec3::new((i % 201) as f32 / 100.0 - 1.0, 0.0, (i / 201) as f32 / 99.5 - 1.0))
                .map(|q| m.transform_point3(q).distance(p))
                .fold(f32::MAX, f32::min);
            assert!(strip.distance(p) <= real + 1e-3, "{p}: {} is more than {real}", strip.distance(p));
        }
    }

    #[test]
    fn cone_test_keeps_every_sphere_the_cone_touches() {
        let spot = Spot { direction: Vec3::NEG_Y, inner: 0.3, outer: 0.5 };
        let hit = |x, y, r| sphere_in_cone(Vec3::ZERO, &spot, Vec3::new(x, y, 0.0), r);
        assert!(hit(0.0, -5.0, 0.1) && hit(2.0, -5.0, 0.1) && hit(3.2, -5.0, 0.6));
        assert!(!hit(3.2, -5.0, 0.1) && !hit(0.0, 5.0, 1.0));
        assert!(hit(0.0, 0.2, 0.5), "the light is inside the sphere");
    }

    #[test]
    fn sun_shadow_moves_in_whole_texels() {
        let env = Environment { shadow: Some(Shadow::Sun { radius: 10.0, strength: 1.0 }), ..Default::default() };
        let texel_of = |x: f32| {
            let eye = Vec3::new(x, 1.7, 0.0);
            let camera = Camera::perspective(eye, eye + Vec3::new(x.sin(), 0.0, -1.0), Vec3::Y, 1.0, 1.0, 0.1, 50.0);
            let v = shadow_view(&env, &camera, 1024).unwrap().unwrap();
            v.view_proj.project_point3(Vec3::new(1.0, 2.0, 3.0)) * 512.0
        };
        let first = texel_of(0.0);
        for i in 1..50 {
            let moved = texel_of(i as f32 * 0.037) - first;
            for v in [moved.x, moved.y] {
                assert!((v - v.round()).abs() < 0.02, "moved by {v} texels");
            }
        }
    }
}
