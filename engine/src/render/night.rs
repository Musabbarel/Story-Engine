//! The night street: a test scene that uses every lighting and material feature, each one switchable.
//! Its lightmap and probes are computed here from a list of lamps, without shadows: they stand in for
//! the output of the real baker.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::camera::rh::view::look_to_mat4;
use glam::{Mat4, Quat, UVec3, Vec2, Vec3};

use crate::core::error::{self, AngineError};
use crate::render::scene::build_box_mesh;
use crate::render::{
    Baked, BlobShadow, Camera, CubemapHandle, Custom, CustomShader, DrawItem, DrawList, Environment, Flow, Fog, Light,
    LightmapDesc, LightmapHandle, MAX_LIGHTS, MaterialDesc, MaterialHandle, MeshHandle, Moon, NormalMap, Probe,
    ProbeGrid, Reflective, RenderConfig, Renderer, Shadow, Sky, SkyTextureHandle, Spot, Sun, Texture, TextureArrayDesc,
    TextureData, Vertex, Wind, light_direction, rgb9e5,
};

/// Set of switched-on features.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NightFeatures(u32);

macro_rules! features {
    ($($bit:literal $id:ident $name:literal;)*) => {
        $(const $id: NightFeatures = NightFeatures(1 << $bit);)*
        impl NightFeatures {
            /// Names accepted by `parse`.
            pub const NAMES: &[&str] = &[$($name),*];
        }
    };
}

features! {
    0 LIGHTMAP "lightmap";
    1 PROBES "probes";
    2 LIGHTS "lights";
    3 SHADOW "shadow";
    4 BLOBS "blobs";
    5 MOON "moon";
    6 FOG "fog";
    7 SKY "sky";
    8 SKY_TEXTURE "skytexture";
    9 ALPHA "alpha";
    10 EMISSIVE "emissive";
    11 NORMAL "normal";
    12 REFLECT "reflect";
    13 FLOW "flow";
    14 WIND "wind";
    15 CUSTOM "custom";
    16 RETRO "retro";
}

impl NightFeatures {
    pub const NONE: Self = Self(0);
    /// Everything but `retro`, which is a style and not part of the look we want.
    pub const ALL: Self = Self(0xFFFF);

    /// `none`, `all`, or names separated by commas.
    pub fn parse(list: &str) -> Result<Self, AngineError> {
        let mut set = 0;
        for name in list.split(',') {
            set |= match (name, Self::NAMES.iter().position(|n| *n == name)) {
                ("none", _) => 0,
                ("all", _) => Self::ALL.0,
                (_, Some(i)) => 1 << i,
                (_, None) => {
                    let limit = format!("none, all, {}", Self::NAMES.join(", "));
                    return Err(AngineError::new(error::BAD_VALUE, "--features", format!("`{name}`"), limit));
                }
            };
        }
        Ok(Self(set))
    }

    fn has(self, f: Self) -> bool {
        self.0 & f.0 != 0
    }

    /// Groups for the number keys of the live view: 1 to 9, then 0.
    pub const KEYS: [(&str, Self); 10] = [
        ("baked light", Self(LIGHTMAP.0 | PROBES.0)),
        ("lamps", LIGHTS),
        ("shadows", Self(SHADOW.0 | BLOBS.0)),
        ("fog", FOG),
        ("sky", Self(SKY.0 | SKY_TEXTURE.0 | MOON.0)),
        ("glow", EMISSIVE),
        ("normal maps", NORMAL),
        ("reflections", REFLECT),
        ("flow+wind+road shader", Self(FLOW.0 | WIND.0 | CUSTOM.0)),
        ("PS1 wobble", RETRO),
    ];

    /// Switches a group: off when all of it is on, else on.
    pub fn toggled(self, group: Self) -> Self {
        if self.contains(group) { Self(self.0 & !group.0) } else { Self(self.0 | group.0) }
    }

    pub fn contains(self, group: Self) -> bool {
        self.0 & group.0 == group.0
    }
}

impl std::fmt::Display for NightFeatures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::NONE => f.write_str("none"),
            Self::ALL => f.write_str("all"),
            Self(bits) => {
                let on = Self::NAMES.iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1);
                f.write_str(&on.map(|(_, n)| *n).collect::<Vec<_>>().join(","))
            }
        }
    }
}

/// Street lamp of the fake bake.
#[derive(Clone, Copy)]
struct Lamp {
    position: Vec3,
    color: Vec3,
    /// 1 = the broken lamps that flicker.
    layer: usize,
}

const SODIUM: Vec3 = Vec3::new(1.0, 0.46, 0.13);
const NIGHT_AMBIENT: Vec3 = Vec3::new(0.012, 0.018, 0.036);
const ROAD_HALF: f32 = 3.5;
/// Street sections, 5 m each, from z = 5 on.
const SECTIONS: i32 = 24;
const SECTION: f32 = 5.0;

impl Lamp {
    /// Light arriving at a point, and the way to the lamp.
    fn at(&self, p: Vec3) -> (Vec3, Vec3) {
        let to = self.position - p;
        let d2 = to.length_squared();
        let dir = to / d2.sqrt().max(1e-3);
        // Shaded lamp: most light goes down.
        let down = (dir.y * 1.3).clamp(0.05, 1.0);
        (self.color * down / (d2 + 0.5), dir)
    }
}

fn lamps() -> Vec<Lamp> {
    (0..40)
        .map(|i| {
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let z = 2.0 - (i / 2) as f32 * 6.0 - if i % 2 == 0 { 0.0 } else { 3.0 };
            Lamp { position: Vec3::new(side * 3.7, 4.75, z), color: SODIUM * 11.0, layer: usize::from(i % 7 == 5) }
        })
        .collect()
}

// --------------------------------------------------------------- noise

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ h >> 12).wrapping_mul(0x297A_2D39);
    ((h ^ h >> 15) & 0xFFFF) as f32 / 65535.0
}

/// Smooth noise in 0..1 that repeats every `period` cells.
fn noise(p: Vec2, period: i32) -> f32 {
    let (i, f) = (p.floor().as_ivec2(), p - p.floor());
    let f = f * f * (3.0 - 2.0 * f);
    let at = |dx: i32, dy: i32| hash((i.x + dx).rem_euclid(period), (i.y + dy).rem_euclid(period));
    let low = at(0, 0) + (at(1, 0) - at(0, 0)) * f.x;
    let high = at(0, 1) + (at(1, 1) - at(0, 1)) * f.x;
    low + (high - low) * f.y
}

// ------------------------------------------------------------ textures

const TEX: u32 = 128;

/// Layers of the color array.
#[derive(Clone, Copy)]
enum C {
    Asphalt,
    Snow,
    Facade,
    Lit0,
    Lit1,
    Lit2,
    Roof,
    Bark,
    Twigs,
    Fence,
    Metal,
    Cloth,
    Skin,
    Water,
    Noise,
    Count,
}

/// Layers of the data array.
#[derive(Clone, Copy)]
enum D {
    RoughNormal,
    PanelNormal,
    Flow,
    Count,
}

/// Window of the facade at a texel: (column, row, position inside it in 0..1).
fn window_at(x: u32, y: u32) -> Option<(i32, i32, Vec2)> {
    let (cx, cy) = (x % 21, y % 25);
    ((5..16).contains(&cx) && (6..18).contains(&cy) && x < 126 && y < 125)
        .then(|| ((x / 21) as i32, (y / 25) as i32, Vec2::new((cx - 5) as f32 / 11.0, (cy - 6) as f32 / 12.0)))
}

fn color_texel(layer: usize, x: u32, y: u32) -> [f32; 4] {
    let uv = Vec2::new(x as f32, y as f32) / TEX as f32;
    let grain = hash(x as i32, y as i32 + layer as i32 * 977);
    let soft = noise(uv * 8.0, 8) * 0.6 + noise(uv * 32.0, 32) * 0.4;
    let gray = |v: f32| [v, v, v, 1.0];
    let tint = |c: [f32; 3], v: f32| [c[0] * v, c[1] * v, c[2] * v, 1.0];
    let is = |c: C| layer == c as usize;
    let lit = [C::Lit0, C::Lit1, C::Lit2].iter().position(|&c| is(c));
    if is(C::Asphalt) {
        gray(0.24 + soft * 0.12 + grain * 0.10)
    } else if is(C::Snow) {
        tint([0.82, 0.86, 0.92], 0.86 + soft * 0.12 + grain * 0.05)
    } else if is(C::Facade) {
        // Concrete panels with dark seams.
        let seam = x % 42 == 0 || y % 25 == 0;
        match window_at(x, y) {
            Some((_, _, p)) if p.x < 0.09 || p.y < 0.09 || (p.x - 0.5).abs() < 0.05 => gray(0.62),
            Some(_) => tint([0.10, 0.12, 0.16], 1.0),
            None if seam => gray(0.28),
            None => tint([0.56, 0.54, 0.50], 0.82 + soft * 0.2 + grain * 0.06),
        }
    } else if let Some(pattern) = lit {
        // Emissive mask: about a third of the windows, with curtains.
        match window_at(x, y) {
            Some((c, r, p)) if p.x >= 0.09 && p.y >= 0.09 && (p.x - 0.5).abs() >= 0.05 => {
                let h = hash(c + 31 * pattern as i32, r * 7 + pattern as i32);
                let warm = if h > 0.93 { [0.55, 0.75, 1.0] } else { [1.0, 0.72, 0.36] };
                let curtain = if (p.x - 0.5).abs() > 0.28 { 0.55 } else { 1.0 };
                if h > 0.66 { tint(warm, curtain * (0.75 + 0.25 * (1.0 - p.y))) } else { [0.0, 0.0, 0.0, 1.0] }
            }
            _ => [0.0, 0.0, 0.0, 1.0],
        }
    } else if is(C::Roof) {
        gray(0.20 + grain * 0.06 + if y % 16 == 0 { -0.08 } else { 0.0 })
    } else if is(C::Bark) {
        tint([0.34, 0.28, 0.23], 0.6 + noise(Vec2::new(uv.x * 32.0, uv.y * 4.0), 32) * 0.6)
    } else if is(C::Twigs) {
        // Bare branches: a few crossing families of thin lines, denser at the bottom.
        let mut hit = false;
        for i in 0..14 {
            let lean = (hash(i, 5) - 0.5) * 1.6;
            let from = 0.5 + (hash(i, 9) - 0.5) * 0.25;
            let up = 1.0 - uv.y;
            let wobble = (up * 9.0 + i as f32).sin() * 0.02;
            let start = hash(i, 3) * 0.3;
            let line = from + lean * (up - start) + wobble;
            hit |= up > start && (uv.x - line).abs() < 0.013 * (1.35 - up);
        }
        [0.20, 0.17, 0.15, if hit { 1.0 } else { 0.0 }]
    } else if is(C::Fence) {
        let bar = x % 16 < 3 || (12..17).contains(&y) || (104..109).contains(&y);
        [0.16, 0.20, 0.18, if bar { 1.0 } else { 0.0 }]
    } else if is(C::Metal) {
        gray(0.55 + grain * 0.05)
    } else if is(C::Cloth) {
        tint([0.42, 0.40, 0.44], 0.75 + if (x + y) % 4 < 2 { 0.1 } else { 0.0 } + soft * 0.2)
    } else if is(C::Skin) {
        tint([0.86, 0.62, 0.50], 0.85 + soft * 0.15)
    } else if is(C::Water) {
        let ripple = noise(uv * Vec2::new(8.0, 16.0) + noise(uv * 4.0, 4) * 2.0, 16);
        tint([0.20, 0.27, 0.33], 0.5 + ripple * 0.9)
    } else {
        gray(soft)
    }
}

/// Texels of a tangent-space normal map from a height function in uv.
fn normal_texel(x: u32, y: u32, height: impl Fn(Vec2) -> f32) -> [f32; 4] {
    let step = 1.0 / TEX as f32;
    let uv = Vec2::new(x as f32, y as f32) * step;
    let (h, hx, hy) = (height(uv), height(uv + Vec2::X * step), height(uv + Vec2::Y * step));
    let n = Vec3::new(h - hx, hy - h, 1.0).normalize() * 0.5 + 0.5;
    [n.x, n.y, n.z, 1.0]
}

fn data_texel(layer: usize, x: u32, y: u32) -> [f32; 4] {
    if layer == D::RoughNormal as usize {
        normal_texel(x, y, |uv| noise(uv * 16.0, 16) * 4.0 + noise(uv * 48.0, 48) * 1.2)
    } else if layer == D::PanelNormal as usize {
        let seam = |v: f32, n: f32| ((v * n).fract() - 0.5).abs() * 2.0;
        normal_texel(x, y, |uv| {
            let s = seam(uv.x, 3.05).max(seam(uv.y, 5.12));
            noise(uv * 40.0, 40) * 0.5 - if s > 0.93 { 2.0 } else { 0.0 }
        })
    } else {
        // Flow along -v, with slow swirls.
        let uv = Vec2::new(x as f32, y as f32) / TEX as f32;
        [0.5 + (noise(uv * 4.0, 4) - 0.5) * 0.5, 0.9, 0.5, 1.0]
    }
}

fn texture_bytes(layers: usize, texel: impl Fn(usize, u32, u32) -> [f32; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(layers * (TEX * TEX * 4) as usize);
    for layer in 0..layers {
        for y in 0..TEX {
            for x in 0..TEX {
                out.extend(texel(layer, x, y).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
            }
        }
    }
    out
}

// -------------------------------------------------------------- meshes

type MeshData = (Vec<Vertex>, Vec<u32>);

/// `n` x `m` quads over the unit square; `shape` gives position and uv, normals come from its slope.
/// `uv2` is the unit square.
fn surface(n: u32, m: u32, shape: impl Fn(Vec2) -> (Vec3, Vec2)) -> MeshData {
    let mut vertices = Vec::new();
    for j in 0..=m {
        for i in 0..=n {
            let at = Vec2::new(i as f32 / n as f32, j as f32 / m as f32);
            let (p, uv) = shape(at);
            let e = 0.01;
            let dx = shape(at + Vec2::X * e).0 - shape(at - Vec2::X * e).0;
            let dy = shape(at + Vec2::Y * e).0 - shape(at - Vec2::Y * e).0;
            vertices.push(Vertex::new(p, dy.cross(dx).normalize_or(Vec3::Y), uv, at));
        }
    }
    let mut indices = Vec::new();
    for j in 0..m {
        for i in 0..n {
            let a = j * (n + 1) + i;
            let (b, c, d) = (a + n + 1, a + n + 2, a + 1);
            indices.extend([a, b, c, a, c, d]);
        }
    }
    (vertices, indices)
}

/// Upright cylinder or cone without caps, y from 0 to `height`.
fn tube(sides: u32, rings: u32, bottom: f32, top: f32, height: f32, bend: f32) -> MeshData {
    surface(sides, rings, |at| {
        let (up, angle) = (1.0 - at.y, at.x * TAU);
        let r = bottom + (top - bottom) * up;
        let lean = bend * up * up;
        (Vec3::new(angle.sin() * r + lean, up * height, angle.cos() * r), Vec2::new(at.x, up * height))
    })
}

fn ellipsoid(sides: u32, rings: u32, size: Vec3) -> MeshData {
    surface(sides, rings, |at| {
        let (a, b) = (at.x * TAU, at.y * PI);
        (Vec3::new(a.sin() * b.sin(), b.cos(), a.cos() * b.sin()) * size, at)
    })
}

/// Crossed upright cards with the root at the origin.
fn cards(count: u32, width: f32, height: f32, cells: u32) -> MeshData {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for i in 0..count {
        let (sin, cos) = (i as f32 * PI / count as f32).sin_cos();
        let (v, x) = surface(cells, cells, |at| {
            let side = (at.x - 0.5) * width;
            (Vec3::new(side * cos, (1.0 - at.y) * height, side * sin), at)
        });
        let first = vertices.len() as u32;
        vertices.extend(v);
        indices.extend(x.iter().map(|i| i + first));
    }
    (vertices, indices)
}

/// Four walls around the origin, y from 0; uv2 is one strip around the house.
fn walls(half_x: f32, height: f32, half_z: f32, cells: u32) -> MeshData {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    let sides = [
        (Vec3::Z, half_x, half_z),
        (Vec3::X, half_z, half_x),
        (Vec3::NEG_Z, half_x, half_z),
        (Vec3::NEG_X, half_z, half_x),
    ];
    for (i, (normal, half_width, out)) in sides.into_iter().enumerate() {
        let right = Vec3::Y.cross(normal);
        let (v, x) = surface(cells, cells, |at| {
            let p = right * ((at.x - 0.5) * 2.0 * half_width) + Vec3::Y * ((1.0 - at.y) * height) + normal * out;
            (p, at)
        });
        let first = vertices.len() as u32;
        let strip = |uv2: [u16; 2]| {
            // Keep clear of the neighbor's texels.
            let u = f32::from(uv2[0]) / 65535.0 * 0.96 + 0.02;
            [((i as f32 + u) / 4.0 * 65535.0) as u16, uv2[1]]
        };
        vertices.extend(v.into_iter().map(|v| Vertex { uv2: strip(v.uv2), ..v }));
        indices.extend(x.iter().map(|i| i + first));
    }
    (vertices, indices)
}

// ----------------------------------------------------------- fake bake

const PAGE: u32 = 512;

/// One lightmap page with two light layers, filled rectangle by rectangle in rows.
struct Bake {
    lamps: Vec<Lamp>,
    color: Vec<Vec3>,
    direction: Vec<u32>,
    x: u32,
    y: u32,
    row: u32,
}

impl Bake {
    fn new() -> Self {
        let texels = (PAGE * PAGE * 2) as usize;
        Self {
            lamps: lamps(),
            color: vec![Vec3::ZERO; texels],
            direction: vec![light_direction(Vec3::Y, 0.0); texels],
            x: 0,
            y: 0,
            row: 0,
        }
    }

    /// Lights a mesh and returns where its light is stored.
    fn add(&mut self, (vertices, indices): &MeshData, transform: Mat4, (w, h): (u32, u32)) -> Baked {
        if self.x + w > PAGE {
            (self.x, self.y, self.row) = (0, self.y + self.row, 0);
        }
        assert!(self.y + h <= PAGE, "test lightmap is full");
        let corner = Vec2::new(self.x as f32, self.y as f32);
        (self.x, self.row) = (self.x + w, self.row.max(h));
        // uv2 0..1 spans the texel centers, so that filtering never reads the neighbor.
        let span = Vec2::new((w - 1) as f32, (h - 1) as f32);
        let points: Vec<_> = vertices
            .iter()
            .map(|v| {
                let uv2 = Vec2::new(f32::from(v.uv2[0]), f32::from(v.uv2[1])) / 65535.0;
                let n = Vec3::from_array([v.normal[0], v.normal[1], v.normal[2]].map(f32::from));
                let normal = transform.transform_vector3(n).normalize_or(Vec3::Y);
                (uv2 * span, transform.transform_point3(Vec3::from_array(v.pos)), normal)
            })
            .collect();
        for t in indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| points[i as usize]);
            let area = (b.0 - a.0).perp_dot(c.0 - a.0);
            if area == 0.0 {
                continue;
            }
            let (min, max) = (a.0.min(b.0).min(c.0).floor(), a.0.max(b.0).max(c.0).ceil());
            for y in min.y as u32..=(max.y as u32).min(h - 1) {
                for x in min.x as u32..=(max.x as u32).min(w - 1) {
                    let p = Vec2::new(x as f32, y as f32);
                    let wb = (p - a.0).perp_dot(c.0 - a.0) / area;
                    let wc = (b.0 - a.0).perp_dot(p - a.0) / area;
                    let wa = 1.0 - wb - wc;
                    if wa < -0.01 || wb < -0.01 || wc < -0.01 {
                        continue;
                    }
                    let position = a.1 * wa + b.1 * wb + c.1 * wc;
                    let normal = (a.2 * wa + b.2 * wb + c.2 * wc).normalize_or(Vec3::Y);
                    let texel = ((corner.y as u32 + y) * PAGE + corner.x as u32 + x) as usize;
                    self.light(texel, position, normal);
                }
            }
        }
        let size = PAGE as f32;
        Baked::Lightmap { page: 0, scale: span / size, offset: (corner + 0.5) / size }
    }

    fn light(&mut self, texel: usize, position: Vec3, normal: Vec3) {
        let mut sum = [NIGHT_AMBIENT, Vec3::ZERO];
        let mut towards = [Vec3::ZERO; 2];
        for lamp in &self.lamps {
            let (color, dir) = lamp.at(position);
            let received = color * normal.dot(dir).max(0.0);
            sum[lamp.layer] += received;
            towards[lamp.layer] += dir * received.x;
        }
        for layer in 0..2 {
            let at = texel + layer * (PAGE * PAGE) as usize;
            self.color[at] = sum[layer];
            // Length of the mean direction: 1 when all light comes from one lamp.
            let amount = towards[layer].length() / sum[layer].x.max(1e-6);
            self.direction[at] = light_direction(towards[layer], amount);
        }
    }

    fn probe(&self, position: Vec3) -> Probe {
        [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z].map(|normal| {
            let direct: Vec3 = self
                .lamps
                .iter()
                .map(|l| {
                    let (color, dir) = l.at(position);
                    color * normal.dot(dir).max(0.0)
                })
                .sum();
            // Snow throws a good part of the light back up.
            let bounce = if normal == Vec3::NEG_Y { SODIUM * 0.12 } else { SODIUM * 0.03 };
            rgb9e5(NIGHT_AMBIENT + direct + bounce)
        })
    }
}

const PROBE_COUNTS: UVec3 = UVec3::new(9, 3, 32);
const PROBE_ORIGIN: Vec3 = Vec3::new(-16.0, 0.3, -116.0);
const PROBE_SPACING: Vec3 = Vec3::new(4.0, 2.0, 4.0);

// --------------------------------------------------------------- scene

pub struct NightScene {
    features: NightFeatures,
    pub camera: Camera,
    /// Turns world space into the space of `camera`.
    to_view: Mat4,
    env: Environment,
    statics: Vec<DrawItem>,
    /// Material and mesh of the moving parts.
    people: Vec<[(MeshHandle, MaterialHandle); 2]>,
    car: Vec<(MeshHandle, MaterialHandle, Mat4)>,
    hands: Vec<(MeshHandle, MaterialHandle, Mat4)>,
    probes: Vec<Probe>,
}

struct Builder<'a> {
    r: &'a mut Renderer,
    f: NightFeatures,
    colors: crate::render::TextureArrayHandle,
    data: crate::render::TextureArrayHandle,
    bake: Bake,
    probes: Vec<Probe>,
    items: Vec<DrawItem>,
    triangles: u32,
    made: i32,
}

impl Builder<'_> {
    fn color(&self, c: C) -> Texture {
        Texture { array: self.colors, layer: c as u32 }
    }

    fn data(&self, d: D) -> Texture {
        Texture { array: self.data, layer: d as u32 }
    }

    /// Every object gets its own material with a slightly different tint, so that no two draws merge:
    /// the scene is meant to have 500 draw calls.
    fn material(&mut self, desc: MaterialDesc) -> Result<MaterialHandle, AngineError> {
        self.made += 1;
        let vary = 0.94 + hash(self.made, 77) * 0.12;
        let retro = self.f.has(RETRO);
        let base_color = desc.base_color.map(|c| c * vary);
        self.r.create_material(&MaterialDesc { base_color, snap: retro, affine: retro, ..desc })
    }

    fn normal(&self, d: D, strength: f32) -> Option<NormalMap> {
        self.f.has(NORMAL).then(|| NormalMap { texture: self.data(d), strength })
    }

    fn reflective(&self, metallic: f32, roughness: f32) -> Option<Reflective> {
        self.f.has(REFLECT).then_some(Reflective { metallic, roughness })
    }

    fn mesh(&mut self, data: &MeshData) -> Result<MeshHandle, AngineError> {
        self.r.create_mesh(&data.0, &data.1)
    }

    /// Object lit by the lightmap.
    fn mapped(
        &mut self,
        data: &MeshData,
        desc: MaterialDesc,
        transform: Mat4,
        texels: (u32, u32),
    ) -> Result<(), AngineError> {
        let (mesh, material) = (self.mesh(data)?, self.material(desc)?);
        let baked = if self.f.has(LIGHTMAP) { self.bake.add(data, transform, texels) } else { Baked::None };
        self.push(mesh, data.1.len(), DrawItem { baked, ..DrawItem::new(mesh, material, transform) });
        Ok(())
    }

    /// Static object lit by the nearest probes.
    fn probed(
        &mut self,
        mesh: MeshHandle,
        indices: usize,
        desc: MaterialDesc,
        transform: Mat4,
    ) -> Result<(), AngineError> {
        let material = self.material(desc)?;
        let baked = baked_probe(self.f, &self.probes, transform.w_axis.truncate() + Vec3::Y);
        self.push(mesh, indices, DrawItem { baked, casts_shadow: true, ..DrawItem::new(mesh, material, transform) });
        Ok(())
    }

    fn push(&mut self, _: MeshHandle, indices: usize, item: DrawItem) {
        self.triangles += indices as u32 / 3;
        self.items.push(item);
    }
}

fn baked_probe(features: NightFeatures, probes: &[Probe], position: Vec3) -> Baked {
    if !features.has(PROBES) {
        return Baked::None;
    }
    let grid = ProbeGrid { origin: PROBE_ORIGIN, spacing: PROBE_SPACING, counts: PROBE_COUNTS, probes };
    Baked::Probe(grid.sample(position))
}

impl NightScene {
    pub const TRIANGLES: u32 = 100_000;
    pub const DRAWS: usize = 500;

    /// Renderer settings the scene needs.
    pub fn config() -> RenderConfig {
        let asphalt = include_bytes!(concat!(env!("OUT_DIR"), "/wet_asphalt.spv"));
        RenderConfig { custom_shaders: vec![CustomShader::built_in("wet_asphalt", asphalt)], ..RenderConfig::default() }
    }

    pub fn build(r: &mut Renderer, f: NightFeatures) -> Result<Self, AngineError> {
        let array = |r: &mut Renderer, layers: usize, srgb, rgba8: Vec<u8>| {
            let desc = TextureArrayDesc {
                width: TEX,
                height: TEX,
                data: TextureData::Rgba8 { layers: layers as u32, pixels: &rgba8, generate_mips: true },
                srgb,
            };
            r.create_texture_array(&desc)
        };
        let colors = array(r, C::Count as usize, true, texture_bytes(C::Count as usize, color_texel))?;
        let data = array(r, D::Count as usize, false, texture_bytes(D::Count as usize, data_texel))?;
        let bake = Bake::new();
        let mut probes = Vec::new();
        for z in 0..PROBE_COUNTS.z {
            for y in 0..PROBE_COUNTS.y {
                for x in 0..PROBE_COUNTS.x {
                    probes.push(bake.probe(PROBE_ORIGIN + PROBE_SPACING * UVec3::new(x, y, z).as_vec3()));
                }
            }
        }
        let mut b = Builder { r, f, colors, data, bake, probes, items: Vec::new(), triangles: 0, made: 0 };

        build_ground(&mut b)?;
        build_houses(&mut b)?;
        build_props(&mut b)?;
        let (people, car, hands) = build_moving(&mut b)?;
        fill_with_snow_heaps(&mut b)?;

        let camera = Camera::perspective(
            Vec3::new(-0.9, 1.65, 5.6),
            Vec3::new(0.5, 1.75, -14.0),
            Vec3::Y,
            62f32.to_radians(),
            b.r.aspect(),
            0.08,
            160.0,
        );
        let Builder { r, bake, probes, items, .. } = b;
        let env = environment(r, f, &bake)?;
        let to_view = view_of(&camera);
        Ok(Self { features: f, camera, to_view, env, statics: items, people, car, hands, probes })
    }

    /// Camera of the live view: a long loop through the street around its middle.
    pub fn orbit(&self, angle: f32, aspect: f32) -> Camera {
        let eye = Vec3::new(angle.sin() * 2.9, 2.4, -14.0 + angle.cos() * 17.0);
        Camera::perspective(eye, Vec3::new(0.0, 2.0, -14.0), Vec3::Y, 62f32.to_radians(), aspect, 0.08, 160.0)
    }

    /// Fills the draw list and returns the lighting for `time` in seconds. The hands stay in front of
    /// `camera`. Does not allocate.
    pub fn populate(&self, time: f32, camera: &Camera, draws: &mut DrawList) -> Result<Environment, AngineError> {
        let f = self.features;
        draws.clear();
        for item in &self.statics {
            draws.push(*item)?;
        }
        let mut env = self.env;
        env.time = time;
        // Two broken lamps flicker.
        let flicker = (time * 13.0).sin() + (time * 7.3).sin() > 0.6;
        env.lightmap_intensity[1] = if flicker { 0.35 } else { 1.0 };

        for (i, parts) in self.people.iter().enumerate() {
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let stroll = (time * 0.25 + i as f32).sin() * 0.8;
            let feet = Vec3::new(side * (1.5 + 0.4 * (i % 3) as f32), 0.02, -1.6 - i as f32 * 3.1 + stroll);
            let baked = baked_probe(f, &self.probes, feet + Vec3::Y);
            let turn = Quat::from_rotation_y(side * 0.9 + i as f32);
            for (&(mesh, material), up) in parts.iter().zip([0.78, 1.62]) {
                let transform = Mat4::from_rotation_translation(turn, feet + Vec3::Y * up);
                draws.push(DrawItem { baked, casts_shadow: true, ..DrawItem::new(mesh, material, transform) })?;
            }
            if f.has(BLOBS) {
                draws.push_blob(BlobShadow { position: feet, normal: Vec3::Y, radius: 0.55, strength: 0.6 })?;
            }
        }

        let car_at = Vec3::new(1.55, 0.0, -21.0 + (time * 0.3).sin());
        let car = Mat4::from_translation(car_at);
        let baked = baked_probe(f, &self.probes, car_at + Vec3::Y);
        for &(mesh, material, local) in &self.car {
            draws.push(DrawItem { baked, casts_shadow: true, ..DrawItem::new(mesh, material, car * local) })?;
        }
        if f.has(BLOBS) {
            let position = car_at + Vec3::Y * 0.02;
            draws.push_blob(BlobShadow { position, normal: Vec3::Y, radius: 2.4, strength: 0.7 })?;
        }

        let hands = view_of(camera).inverse() * self.to_view;
        let baked = baked_probe(f, &self.probes, hands.transform_point3(FLAME));
        for &(mesh, material, transform) in &self.hands {
            let transform = hands * transform;
            draws.push(DrawItem { baked, ..DrawItem::new(mesh, material, transform) })?;
        }
        if f.has(LIGHTS) {
            for (light, x) in env.lights[1..3].iter_mut().zip([-0.6, 0.6]) {
                if let Some(l) = light {
                    l.position = car_at + Vec3::new(x, 0.65, 2.25);
                }
            }
            if let Some(l) = &mut env.lights[3] {
                l.position = hands.transform_point3(l.position);
                l.color *= 0.9 + 0.1 * (time * 17.0).sin() * (time * 11.0).cos();
            }
        }
        Ok(env)
    }
}

fn view_of(camera: &Camera) -> Mat4 {
    look_to_mat4(camera.eye, camera.forward, Vec3::Y)
}

const FLAME: Vec3 = Vec3::new(-0.76, 1.53, 5.06);

fn environment(r: &mut Renderer, f: NightFeatures, bake: &Bake) -> Result<Environment, AngineError> {
    let mut lights = [None; MAX_LIGHTS];
    let spot = |position, direction, color, range, inner, outer| {
        Some(Light { position, range, color, spot: Some(Spot { direction, inner, outer }) })
    };
    if f.has(LIGHTS) || f.has(SHADOW) {
        // A real lamp over the first people: the one with the live shadow.
        let at = Vec3::new(-3.2, 4.6, -5.6);
        lights[0] = spot(at, Vec3::new(0.62, -1.0, 0.25), SODIUM * 34.0, 14.0, 0.5, 0.95);
    }
    if f.has(LIGHTS) {
        let beam = Vec3::new(0.0, -0.10, 1.0);
        lights[1] = spot(Vec3::ZERO, beam, Vec3::new(1.0, 0.92, 0.72) * 60.0, 26.0, 0.12, 0.42);
        lights[2] = lights[1];
        let match_color = Vec3::new(1.0, 0.50, 0.16) * 0.16;
        lights[3] = Some(Light { position: FLAME + Vec3::Y * 0.03, range: 2.2, color: match_color, spot: None });
        for (i, light) in lights[4..].iter_mut().enumerate() {
            // Bulbs over the entrances of the first twelve houses.
            let (side, z) = house_place(i as i32);
            let color = if i % 3 == 1 { Vec3::new(0.55, 0.85, 1.0) } else { Vec3::new(1.0, 0.72, 0.38) };
            let position = Vec3::new(side * 8.3, 2.7, z);
            *light = Some(Light { position, range: 8.0, color: color * 7.0, spot: None });
        }
    }
    let lightmap: Option<LightmapHandle> = if f.has(LIGHTMAP) {
        let color: Vec<u32> = bake.color.iter().map(|&c| rgb9e5(c)).collect();
        Some(r.create_lightmap(&LightmapDesc {
            width: PAGE,
            height: PAGE,
            pages: 1,
            layers: 2,
            color: &color,
            direction: f.has(NORMAL).then_some(&bake.direction),
        })?)
    } else {
        None
    };
    let (zenith, horizon) = (Vec3::new(0.0035, 0.008, 0.030), Vec3::new(0.034, 0.034, 0.058));
    let texture: Option<SkyTextureHandle> =
        if f.has(SKY_TEXTURE) { Some(cloudy_sky(r, zenith, horizon)?) } else { None };
    let sky = (f.has(SKY) || f.has(SKY_TEXTURE)).then_some(Sky {
        zenith,
        horizon,
        texture,
        stars: 0.5,
        moon: Some(Moon { direction: MOON_DIRECTION, color: Vec3::new(0.75, 0.78, 0.82), radius: 0.032 }),
    });
    let reflection: Option<CubemapHandle> =
        if f.has(REFLECT) { Some(street_cubemap(r, zenith, horizon)?) } else { None };
    Ok(Environment {
        background: Vec3::new(0.006, 0.009, 0.02),
        ambient_sky: Vec3::new(0.10, 0.085, 0.08),
        ambient_ground: Vec3::new(0.05, 0.036, 0.03),
        sun: f.has(MOON).then_some(Sun { direction: MOON_DIRECTION, color: Vec3::new(0.020, 0.028, 0.050) }),
        lights,
        shadow: f.has(SHADOW).then_some(Shadow::Light { index: 0, strength: 1.0 }),
        lightmap,
        reflection,
        sky,
        fog: f.has(FOG).then_some(Fog { density: 0.016, falloff: 0.12, height: 0.0 }),
        ..Environment::default()
    })
}

const MOON_DIRECTION: Vec3 = Vec3::new(0.30, 0.42, -1.0);

fn cloudy_sky(r: &mut Renderer, zenith: Vec3, horizon: Vec3) -> Result<SkyTextureHandle, AngineError> {
    let (w, h) = (256u32, 128u32);
    let mut texels = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let up = (y as f32 / h as f32 * PI).cos().max(0.0);
        for x in 0..w {
            let u = x as f32 / w as f32;
            let cells = |n: f32| noise(Vec2::new(u * n, y as f32 / h as f32 * n), n as i32);
            let cloud = ((cells(8.0) * 0.6 + cells(24.0) * 0.4 - 0.42) * 3.0).clamp(0.0, 1.0);
            // The town lights the clouds from below.
            let glow = SODIUM * 0.035 * (1.0 - up).powi(3);
            let clear = horizon + (zenith - horizon) * up.sqrt();
            texels.push(rgb9e5(clear + (glow + Vec3::splat(0.010)) * cloud));
        }
    }
    r.create_sky_texture((w, h), &texels)
}

/// Sky above, dark street below, two rows of lamps.
fn street_cubemap(r: &mut Renderer, zenith: Vec3, horizon: Vec3) -> Result<CubemapHandle, AngineError> {
    const SIZE: u32 = 64;
    let mut texels = Vec::with_capacity((SIZE * SIZE * 6) as usize);
    for face in 0..6 {
        for y in 0..SIZE {
            for x in 0..SIZE {
                let [s, t] = [x, y].map(|v| (v as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0);
                let dir = match face {
                    0 => Vec3::new(1.0, -t, -s),
                    1 => Vec3::new(-1.0, -t, s),
                    2 => Vec3::new(s, 1.0, t),
                    3 => Vec3::new(s, -1.0, -t),
                    4 => Vec3::new(s, -t, 1.0),
                    _ => Vec3::new(-s, -t, -1.0),
                }
                .normalize();
                let mut c = if dir.y > 0.0 { horizon + (zenith - horizon) * dir.y.sqrt() } else { horizon * 0.4 };
                for side in [-3.7, 3.7] {
                    for i in -6..=6 {
                        let lamp = Vec3::new(side, 3.2, i as f32 * 6.0 + 2.0);
                        let size = 0.35 / lamp.length() + 0.012;
                        if dir.angle_between(lamp) < size {
                            c += SODIUM * 5.0;
                        }
                    }
                }
                texels.push(rgb9e5(c));
            }
        }
    }
    r.create_cubemap(SIZE, &texels)
}

fn build_ground(b: &mut Builder<'_>) -> Result<(), AngineError> {
    let (asphalt, snow) = (b.color(C::Asphalt), b.color(C::Snow));
    let shader = b.r.custom_shader("wet_asphalt").filter(|_| b.f.has(CUSTOM));
    let road = MaterialDesc { reflective: b.reflective(0.0, 0.42), ..MaterialDesc::default() };
    let road = match shader {
        Some(shader) => MaterialDesc {
            custom: Some(Custom {
                shader,
                textures: [Some(asphalt), Some(snow), Some(b.color(C::Noise)), None],
                params: [ROAD_HALF, 0.4, 0.3, 0.0, 0.0, 0.0, 0.0, 0.0],
            }),
            ..road
        },
        None => MaterialDesc { texture: Some(asphalt), normal_map: b.normal(D::RoughNormal, 1.0), ..road },
    };
    let drift =
        MaterialDesc { texture: Some(snow), normal_map: b.normal(D::RoughNormal, 0.8), ..MaterialDesc::default() };
    for i in 0..SECTIONS {
        let z0 = 5.0 - i as f32 * SECTION;
        let flat = surface(8, 8, |at| {
            let p = Vec3::new((at.x - 0.5) * 2.0 * ROAD_HALF, 0.0, z0 - (1.0 - at.y) * SECTION);
            (p, Vec2::new(p.x, p.z) * 0.4)
        });
        b.mapped(&flat, road, Mat4::IDENTITY, (24, 16))?;
        for side in [-1.0f32, 1.0] {
            // Ploughed bank next to the road, then the yard in front of the houses.
            for (from, to, height) in [(ROAD_HALF, 7.5, 0.30), (7.5, 30.0, 0.12)] {
                let (inner, outer) = if side < 0.0 { (-to, -from) } else { (from, to) };
                let bank = surface(12, 12, |at| {
                    let (x, z) = (inner + (outer - inner) * at.x, z0 - (1.0 - at.y) * SECTION);
                    let across = (x.abs() - from) / (to - from);
                    let rise = (across * 6.0).clamp(0.0, 1.0);
                    let bumps = noise(Vec2::new(x, z) * 0.9 + 200.0, 4096) * height;
                    let ridge = if to < 10.0 { 0.25 * (1.0 - (across * 4.0 - 1.0).abs()).max(0.0) } else { 0.0 };
                    (Vec3::new(x, rise * (0.08 + bumps) + ridge, z), Vec2::new(x, z) * 0.35)
                });
                b.mapped(&bank, drift, Mat4::IDENTITY, (24, 16))?;
            }
        }
    }
    Ok(())
}

/// Side of the street and z of a house.
fn house_place(i: i32) -> (f32, f32) {
    (if i % 2 == 0 { -1.0 } else { 1.0 }, -9.0 - (i / 2) as f32 * 15.0)
}

fn build_houses(b: &mut Builder<'_>) -> Result<(), AngineError> {
    for i in 0..16 {
        let (side, z) = house_place(i);
        let height = 9.0 + (i % 3) as f32 * 2.5;
        let at = Mat4::from_translation(Vec3::new(side * 13.0, 0.0, z));
        let lit = b.color([C::Lit0, C::Lit1, C::Lit2][(i % 3) as usize]);
        let glow = if b.f.has(EMISSIVE) { [1.1; 3] } else { [0.0; 3] };
        let facade = MaterialDesc {
            texture: Some(b.color(C::Facade)),
            emissive: glow,
            emissive_texture: b.f.has(EMISSIVE).then_some(lit),
            normal_map: b.normal(D::PanelNormal, 0.8),
            ..MaterialDesc::default()
        };
        b.mapped(&walls(4.5, height, 6.0, 8), facade, at, (96, 24))?;

        let roof = MaterialDesc { texture: Some(b.color(C::Snow)), ..MaterialDesc::default() };
        let (half, top) = (Vec3::new(4.8, 0.2, 6.3), Vec3::Y * height);
        let slab = build_box_mesh(half, Vec2::splat(4.0));
        let mesh = b.mesh(&slab)?;
        b.probed(mesh, slab.1.len(), roof, at * Mat4::from_translation(top))?;

        let stack = build_box_mesh(Vec3::new(0.5, 0.9, 0.5), Vec2::ONE);
        let mesh = b.mesh(&stack)?;
        let brick = MaterialDesc { texture: Some(b.color(C::Roof)), ..MaterialDesc::default() };
        let place = top + Vec3::new(1.5, 1.0, 2.0);
        b.probed(mesh, stack.1.len(), brick, at * Mat4::from_translation(place))?;

        // Porch roof over the entrance, and the bulb under it.
        let porch = build_box_mesh(Vec3::new(1.0, 0.08, 1.4), Vec2::ONE);
        let mesh = b.mesh(&porch)?;
        b.probed(mesh, porch.1.len(), brick, at * Mat4::from_translation(Vec3::new(-side * 5.4, 2.95, 0.0)))?;
    }
    Ok(())
}

fn build_props(b: &mut Builder<'_>) -> Result<(), AngineError> {
    let pole = tube(8, 6, 0.09, 0.05, 4.9, 0.0);
    let head = build_box_mesh(Vec3::new(0.32, 0.07, 0.14), Vec2::ONE);
    let (pole_mesh, head_mesh) = (b.mesh(&pole)?, b.mesh(&head)?);
    let metal = MaterialDesc {
        texture: Some(b.color(C::Metal)),
        base_color: [0.35, 0.38, 0.36],
        reflective: b.reflective(0.6, 0.5),
        ..MaterialDesc::default()
    };
    for lamp in lamps() {
        let foot = Vec3::new(lamp.position.x + lamp.position.x.signum() * 0.7, 0.0, lamp.position.z);
        b.probed(pole_mesh, pole.1.len(), metal, Mat4::from_translation(foot))?;
        let on = if b.f.has(EMISSIVE) { (SODIUM * 5.0).to_array() } else { [0.0; 3] };
        let shade = MaterialDesc { emissive: on, ..metal };
        let at = lamp.position + Vec3::Y * 0.12;
        b.probed(head_mesh, head.1.len(), shade, Mat4::from_translation(at))?;
    }

    let alpha = b.f.has(ALPHA);
    let trunk = tube(8, 8, 0.16, 0.05, 3.2, 0.25);
    let crown = cards(4, 3.4, 3.6, 4);
    let (trunk_mesh, crown_mesh) = (b.mesh(&trunk)?, b.mesh(&crown)?);
    let wind = b.f.has(WIND).then_some(Wind { strength: 0.035, speed: 1.6 });
    let bark = MaterialDesc { texture: Some(b.color(C::Bark)), wind, ..MaterialDesc::default() };
    let twigs = MaterialDesc {
        texture: Some(b.color(C::Twigs)),
        alpha_cutoff: alpha.then_some(0.3),
        double_sided: alpha,
        wind,
        ..MaterialDesc::default()
    };
    for i in 0..40 {
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        let (row, jitter) = ((i / 2) as f32, hash(i, 41));
        let at = Vec3::new(side * (5.9 + jitter * 1.2), 0.1, 0.5 - row * 5.8 - jitter * 2.0);
        let turn = Mat4::from_translation(at)
            * Mat4::from_rotation_y(jitter * TAU)
            * Mat4::from_scale(Vec3::splat(0.9 + jitter * 0.5));
        b.probed(trunk_mesh, trunk.1.len(), bark, turn)?;
        // Rooted at the ground too, so that trunk and crown sway together.
        b.probed(crown_mesh, crown.1.len(), twigs, turn * Mat4::from_translation(Vec3::new(0.1, 1.4, 0.0)))?;
    }

    let panel = cards(1, 4.9, 1.1, 4);
    let fence_mesh = b.mesh(&panel)?;
    let fence = MaterialDesc {
        texture: Some(b.color(C::Fence)),
        // Low, because thin bars fade in the smaller mips.
        alpha_cutoff: alpha.then_some(0.3),
        double_sided: true,
        ..MaterialDesc::default()
    };
    for i in 2..SECTIONS {
        for side in [-1.0, 1.0] {
            let at = Vec3::new(side * 7.6, 0.05, 2.5 - i as f32 * SECTION);
            let turn = Mat4::from_translation(at) * Mat4::from_rotation_y(FRAC_PI_2);
            b.probed(fence_mesh, panel.1.len(), fence, turn)?;
        }
    }

    // Meltwater running along the left curb.
    let water = surface(2, 24, |at| {
        let p = Vec3::new(-3.42 + at.x * 0.75, 0.035, 5.0 - (1.0 - at.y) * 40.0);
        (p, Vec2::new(at.x, p.z * 0.6))
    });
    let map = b.data(D::Flow);
    let stream = MaterialDesc {
        texture: Some(b.color(C::Water)),
        normal_map: b.normal(D::RoughNormal, 0.5),
        reflective: b.reflective(0.0, 0.12),
        flow: b.f.has(FLOW).then_some(Flow { map, speed: 0.5, strength: 0.5 }),
        ..MaterialDesc::default()
    };
    b.mapped(&water, stream, Mat4::IDENTITY, (4, 64))
}

type Moving = (
    Vec<[(MeshHandle, MaterialHandle); 2]>,
    Vec<(MeshHandle, MaterialHandle, Mat4)>,
    Vec<(MeshHandle, MaterialHandle, Mat4)>,
);

fn build_moving(b: &mut Builder<'_>) -> Result<Moving, AngineError> {
    let coat = tube(10, 6, 0.30, 0.17, 1.45, 0.0);
    let coat =
        (coat.0.into_iter().map(|v| Vertex { pos: [v.pos[0], v.pos[1] - 0.76, v.pos[2]], ..v }).collect(), coat.1);
    let head = ellipsoid(10, 8, Vec3::new(0.13, 0.17, 0.14));
    let (coat_mesh, head_mesh) = (b.mesh(&coat)?, b.mesh(&head)?);
    let mut people = Vec::new();
    for i in 0..6 {
        let base_color = [[0.5, 0.45, 0.4], [0.35, 0.2, 0.2], [0.3, 0.36, 0.45]][i % 3];
        let cloth = MaterialDesc { texture: Some(b.color(C::Cloth)), base_color, ..MaterialDesc::default() };
        let skin = MaterialDesc { texture: Some(b.color(C::Skin)), ..MaterialDesc::default() };
        people.push([(coat_mesh, b.material(cloth)?), (head_mesh, b.material(skin)?)]);
        b.triangles += (coat.1.len() + head.1.len()) as u32 / 3;
    }

    let paint =
        MaterialDesc { base_color: [0.30, 0.05, 0.04], reflective: b.reflective(0.0, 0.25), ..MaterialDesc::default() };
    let glass =
        MaterialDesc { base_color: [0.03, 0.04, 0.05], reflective: b.reflective(0.0, 0.08), ..MaterialDesc::default() };
    let rubber = MaterialDesc { base_color: [0.03; 3], ..MaterialDesc::default() };
    let bulb = if b.f.has(EMISSIVE) { [7.0, 6.4, 5.0] } else { [0.0; 3] };
    let lamp = MaterialDesc { base_color: [0.6; 3], emissive: bulb, ..MaterialDesc::default() };
    let boxed = |x, y, z| build_box_mesh(Vec3::new(x, y, z), Vec2::ONE);
    let wheel = ellipsoid(10, 6, Vec3::new(0.12, 0.31, 0.31));
    let mut car = Vec::new();
    let parts = [
        (boxed(0.80, 0.30, 2.1), paint, vec![Vec3::new(0.0, 0.62, 0.0)]),
        (boxed(0.66, 0.26, 1.0), glass, vec![Vec3::new(0.0, 1.16, -0.15)]),
        (boxed(0.13, 0.10, 0.03), lamp, vec![Vec3::new(-0.6, 0.66, 2.12), Vec3::new(0.6, 0.66, 2.12)]),
        (
            wheel,
            rubber,
            [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)]
                .map(|(x, z)| Vec3::new(x * 0.76, 0.31, z * 1.35))
                .to_vec(),
        ),
    ];
    for (data, desc, places) in parts {
        let mesh = b.mesh(&data)?;
        for place in places {
            car.push((mesh, b.material(desc)?, Mat4::from_translation(place)));
            b.triangles += data.1.len() as u32 / 3;
        }
    }

    let skin = MaterialDesc { texture: Some(b.color(C::Skin)), ..MaterialDesc::default() };
    let sleeve =
        MaterialDesc { texture: Some(b.color(C::Cloth)), base_color: [0.35, 0.33, 0.3], ..MaterialDesc::default() };
    let wood = MaterialDesc { base_color: [0.6, 0.45, 0.28], ..MaterialDesc::default() };
    let flame_color = if b.f.has(EMISSIVE) { [9.0, 4.2, 1.0] } else { [0.0; 3] };
    let flame = MaterialDesc { emissive: flame_color, unlit: true, base_color: [0.0; 3], ..MaterialDesc::default() };
    let mut hands = Vec::new();
    // Each hand: palm, fingers curled around the flame, thumb, sleeve.
    for side in [-1.0f32, 1.0] {
        let palm_at = Vec3::new(FLAME.x + side * 0.055, FLAME.y - 0.075, FLAME.z + 0.02);
        let turn = Quat::from_rotation_z(-side * 0.35) * Quat::from_rotation_x(-0.35);
        let palm = Mat4::from_rotation_translation(turn, palm_at);
        let data = ellipsoid(10, 8, Vec3::new(0.022, 0.055, 0.042));
        let mesh = b.mesh(&data)?;
        hands.push((mesh, b.material(skin)?, palm));
        b.triangles += data.1.len() as u32 / 3;
        let finger = ellipsoid(8, 6, Vec3::new(0.0105, 0.036, 0.011));
        let finger_mesh = b.mesh(&finger)?;
        for i in 0..5 {
            let thumb = i == 4;
            let (up, forward) =
                if thumb { (0.02, 0.045) } else { (0.062 - i as f32 * 0.004, 0.025 - i as f32 * 0.021) };
            let bend = Quat::from_rotation_z(side * if thumb { 0.9 } else { 0.55 });
            let local = Mat4::from_rotation_translation(bend, Vec3::new(-side * 0.012, up, forward));
            hands.push((finger_mesh, b.material(skin)?, palm * local));
            b.triangles += finger.1.len() as u32 / 3;
        }
        let arm = tube(10, 4, 0.05, 0.036, 0.26, 0.0);
        let arm_mesh = b.mesh(&arm)?;
        let local = Mat4::from_rotation_translation(Quat::from_rotation_x(-0.75), Vec3::new(side * 0.01, -0.225, 0.17));
        hands.push((arm_mesh, b.material(sleeve)?, palm * local));
        b.triangles += arm.1.len() as u32 / 3;
    }
    for (data, desc, at) in [
        (boxed(0.0018, 0.022, 0.0018), wood, FLAME - Vec3::Y * 0.028),
        (ellipsoid(8, 6, Vec3::new(0.0055, 0.015, 0.0055)), flame, FLAME + Vec3::Y * 0.006),
    ] {
        let mesh = b.mesh(&data)?;
        hands.push((mesh, b.material(desc)?, Mat4::from_translation(at)));
        b.triangles += data.1.len() as u32 / 3;
    }
    Ok((people, car, hands))
}

/// Heaps of shovelled snow bring the scene to exactly `DRAWS` items and `TRIANGLES` triangles.
fn fill_with_snow_heaps(b: &mut Builder<'_>) -> Result<(), AngineError> {
    let moving = 6 * 2 + 8 + 16;
    let count = (NightScene::DRAWS - moving - b.items.len()) as u32;
    let left = NightScene::TRIANGLES - b.triangles;
    let drift = MaterialDesc {
        texture: Some(b.color(C::Snow)),
        normal_map: b.normal(D::RoughNormal, 0.8),
        ..MaterialDesc::default()
    };
    for i in 0..count {
        let triangles = (left / count + u32::from(i < left % count)) as usize;
        let seed = i as i32;
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        let size = 0.35 + hash(seed, 11) * 0.65;
        let at = Vec3::new(
            side * (4.3 + hash(seed, 12) * 2.6),
            0.0,
            -0.5 - (i as f32 / count as f32) * 105.0 - hash(seed, 13) * 1.5,
        );
        // The lower half of the ball stays in the ground.
        let cells = (triangles as f32 / 4.0).sqrt().ceil() as u32;
        let mut heap = surface(cells * 2, cells, |t| {
            let (a, up) = (t.x * TAU, (1.0 - t.y) * FRAC_PI_2);
            let lump = 0.8 + 0.4 * noise(Vec2::new(t.x * 6.0, t.y * 4.0) + (seed * 6) as f32, 6);
            let p = Vec3::new(a.sin() * up.cos(), up.sin() * 0.75, a.cos() * up.cos()) * size * lump;
            (p, t * 2.0)
        });
        heap.1.truncate(triangles * 3);
        b.mapped(&heap, drift, Mat4::from_translation(at), (16, 10))?;
        if let Some(item) = b.items.last_mut() {
            item.casts_shadow = true;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_names_parse() {
        assert_eq!(NightFeatures::parse("none").unwrap(), NightFeatures::NONE);
        assert_eq!(NightFeatures::parse("all,retro").unwrap(), NightFeatures(0x1FFFF));
        assert_eq!(NightFeatures::parse("fog,sky").unwrap(), NightFeatures(FOG.0 | SKY.0));
        assert_eq!(NightFeatures::parse("fog,dog").unwrap_err().info.code, "E0004");
    }
}
