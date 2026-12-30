//! Lighting and material options, checked on headless pictures. Needs a Vulkan 1.3 GPU.

use glam::{Mat4, UVec3, Vec2, Vec3};
use story_engine::core::measure::Scopes;
use story_engine::render::*;

/// Small and without dither, 1:1 output, so that picture and light are easy to compare.
const SIZE: (u32, u32) = (128, 128);

struct Rig {
    r: Renderer,
    /// 10 x 10 m, facing up, uv and uv2 0..1 from the far left corner.
    floor: MeshHandle,
    /// 1 x 1 x 1 m cube without uv.
    cube: MeshHandle,
    camera: Camera,
    draws: DrawList,
}

/// No light at all.
fn dark() -> Environment {
    Environment {
        background: Vec3::ZERO,
        ambient_sky: Vec3::ZERO,
        ambient_ground: Vec3::ZERO,
        sun: None,
        ..Default::default()
    }
}

fn lamp(position: Vec3, range: f32, power: f32) -> Light {
    Light { position, range, color: Vec3::splat(power), spot: None }
}

impl Rig {
    fn new() -> Self {
        Self::with(Vec::new())
    }

    fn with(custom_shaders: Vec<CustomShader>) -> Self {
        let config =
            RenderConfig { pipeline_cache: None, internal_size: SIZE, custom_shaders, ..RenderConfig::default() };
        let mut r = Renderer::headless(SIZE, &config).unwrap();
        r.post.dither = 0.0;
        r.post.color_levels = 256;
        // Fine grid, so that per-vertex effects show.
        let n = 20u32;
        let (mut v, mut i) = (Vec::new(), Vec::new());
        for z in 0..=n {
            for x in 0..=n {
                let uv = Vec2::new(x as f32, z as f32) / n as f32;
                v.push(Vertex::new(Vec3::new(uv.x * 10.0 - 5.0, 0.0, uv.y * 10.0 - 5.0), Vec3::Y, uv, uv));
                if x < n && z < n {
                    let a = z * (n + 1) + x;
                    i.extend([a, a + n + 1, a + n + 2, a, a + n + 2, a + 1]);
                }
            }
        }
        let floor = r.create_mesh(&v, &i).unwrap();
        let (v, i) = scene::build_box_mesh(Vec3::splat(0.5), Vec2::ONE);
        let cube = r.create_mesh(&v, &i).unwrap();
        // Straight down from 10 m: the floor fills the picture, x to the right, z down.
        let eye = Vec3::Y * 10.0;
        let fov = 2.0 * 0.5f32.atan();
        let camera = Camera::perspective(eye, Vec3::ZERO, Vec3::NEG_Z, fov, 1.0, 0.1, 100.0);
        Self { r, floor, cube, camera, draws: DrawList::with_capacity(64) }
    }

    fn material(&mut self, desc: MaterialDesc) -> MaterialHandle {
        self.r.create_material(&desc).unwrap()
    }

    fn texture(&mut self, size: u32, srgb: bool, texel: impl Fn(u32, u32) -> [u8; 4]) -> Texture {
        let pixels: Vec<u8> = (0..size * size).flat_map(|i| texel(i % size, i / size)).collect();
        let data = TextureData::Rgba8 { layers: 1, pixels: &pixels, generate_mips: false };
        let desc = TextureArrayDesc { width: size, height: size, data, srgb };
        Texture { array: self.r.create_texture_array(&desc).unwrap(), layer: 0 }
    }

    fn floor(&mut self, desc: MaterialDesc) -> DrawItem {
        DrawItem::new(self.floor, self.material(desc), Mat4::IDENTITY)
    }

    fn shoot(&mut self, env: &Environment, items: &[DrawItem]) -> Shot {
        self.draws.clear();
        items.iter().for_each(|&i| self.draws.push(i).unwrap());
        self.finish(env)
    }

    fn finish(&mut self, env: &Environment) -> Shot {
        self.r.draw(SIZE, &self.camera, env, &self.draws, &Layers::default(), &mut Scopes::default()).unwrap();
        assert_eq!(validation_messages(), 0);
        Shot(self.r.read_pixels().unwrap())
    }
}

struct Shot(Vec<u8>);

impl Shot {
    /// Pixel at a floor position in meters.
    fn at(&self, x: f32, z: f32) -> [i32; 3] {
        let [x, z] = [x, z].map(|v| ((v + 5.0) / 10.0 * 128.0) as usize);
        let i = (z.min(127) * 128 + x.min(127)) * 4;
        [self.0[i], self.0[i + 1], self.0[i + 2]].map(i32::from)
    }

    fn sum(&self, x: f32, z: f32) -> i32 {
        self.at(x, z).iter().sum()
    }

    /// Pixels that differ by more than `tolerance` in any channel.
    fn differing(&self, other: &Shot, tolerance: i32) -> usize {
        let pairs = self.0.as_chunks::<4>().0.iter().zip(other.0.as_chunks::<4>().0);
        pairs.filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| (i32::from(*a) - i32::from(*b)).abs() > tolerance)).count()
    }
}

#[test]
fn point_light_falls_off_and_is_zero_from_its_range_on() {
    let mut t = Rig::new();
    let floor = t.floor(MaterialDesc::default());
    let mut env = dark();
    env.lights[7] = Some(lamp(Vec3::new(-2.0, 1.0, 0.0), 3.0, 4.0));
    let s = t.shoot(&env, &[floor]);
    assert!(s.sum(-2.0, 0.0) > s.sum(-1.0, 0.0) && s.sum(-1.0, 0.0) > s.sum(0.0, 0.0));
    // Range 3 m at 1 m height reaches 2.83 m along the floor.
    assert!(s.sum(0.4, 0.0) > 0);
    assert_eq!((s.sum(1.0, 0.0), s.sum(4.0, 4.0)), (0, 0));
    env.lights[7] = None;
    assert_eq!(t.shoot(&env, &[floor]).sum(-2.0, 0.0), 0);
}

#[test]
fn spot_light_stays_inside_its_cone() {
    let mut t = Rig::new();
    let floor = t.floor(MaterialDesc::default());
    let mut env = dark();
    let spot = Some(Spot { direction: Vec3::NEG_Y, inner: 0.3, outer: 0.5 });
    env.lights[0] = Some(Light { spot, ..lamp(Vec3::Y * 4.0, 20.0, 30.0) });
    let s = t.shoot(&env, &[floor]);
    // The cone meets the floor at 4 * tan(0.5) = 2.19 m.
    assert!(s.sum(0.0, 0.0) > 200 && s.sum(1.9, 0.0) > 0);
    assert_eq!(s.sum(2.4, 0.0), 0);
}

#[test]
fn sun_lights_the_side_that_faces_it() {
    let mut t = Rig::new();
    let m = t.material(MaterialDesc::default());
    t.camera = Camera::perspective(Vec3::Z * 3.0, Vec3::ZERO, Vec3::Y, 0.8, 1.0, 0.1, 100.0);
    let cube = DrawItem::new(t.cube, m, Mat4::from_rotation_y(0.785));
    let sun = Some(Sun { direction: Vec3::X, color: Vec3::ONE });
    let s = t.shoot(&Environment { sun, ..dark() }, &[cube]);
    let (left, right) = (s.sum(-1.0, 0.0), s.sum(1.0, 0.0));
    assert!(right > 200 && left == 0, "left {left}, right {right}");
}

#[test]
fn shadow_is_dark_only_behind_casters() {
    let mut t = Rig::new();
    let floor = t.floor(MaterialDesc::default());
    let m = t.material(MaterialDesc::default());
    let cube = DrawItem::new(t.cube, m, Mat4::from_translation(Vec3::Y * 1.5));
    let casting = DrawItem { casts_shadow: true, ..cube };
    let mut env = dark();
    env.sun = Some(Sun { direction: Vec3::new(1.0, 1.0, 0.0), color: Vec3::ONE });
    let plain = t.shoot(&env, &[floor, cube]);
    // Light from +x at 45 degrees: the shadow of the cube lies around x = -1.5.
    env.shadow = Some(Shadow::Sun { radius: 12.0, strength: 1.0 });
    let s = t.shoot(&env, &[floor, casting]);
    assert_eq!((t.r.stats().shadow_casters, t.r.stats().shadow_draw_calls), (1, 1));
    assert!(plain.sum(-1.5, 0.0) > 200);
    assert_eq!(s.sum(-1.5, 0.0), 0, "in the shadow");
    assert_eq!(s.sum(2.0, 2.0), plain.sum(2.0, 2.0), "lit floor has no shadow acne");
    assert!(s.differing(&plain, 2) < 128 * 128 / 20, "only the shadow changes");

    // No casters in range: the pass does not run and nothing changes.
    let s = t.shoot(&env, &[floor, cube]);
    assert_eq!(t.r.stats().shadow_draw_calls, 0);
    assert_eq!(s.differing(&plain, 0), 0);

    // The same with a spot light straight above, half strength.
    let mut env = dark();
    let spot = Some(Spot { direction: Vec3::NEG_Y, inner: 1.0, outer: 1.1 });
    env.lights[3] = Some(Light { spot, ..lamp(Vec3::new(1.0, 5.0, 0.0), 20.0, 30.0) });
    let plain = t.shoot(&env, &[floor, cube]);
    env.shadow = Some(Shadow::Light { index: 3, strength: 0.5 });
    let s = t.shoot(&env, &[floor, casting]);
    let (lit, shaded) = (plain.sum(-0.8, 0.0), s.sum(-0.8, 0.0));
    assert!(shaded < lit * 9 / 10 && shaded > lit / 3, "lit {lit}, shaded {shaded}");

    env.lights[3] = Some(lamp(Vec3::Y, 5.0, 1.0));
    let e = t.r.draw(SIZE, &t.camera, &env, &t.draws, &Layers::default(), &mut Scopes::default()).unwrap_err();
    assert_eq!(e.info.code, "E0408");
}

#[test]
fn alpha_tested_casters_have_holes_in_their_shadow() {
    let mut t = Rig::new();
    let floor = t.floor(MaterialDesc::default());
    let half = t.texture(2, true, |x, _| [255, 255, 255, if x == 0 { 255 } else { 0 }]);
    // A 10 m sheet, 3 m up and beside the picture; its shadow falls on the floor.
    let sheet = t.floor(MaterialDesc { texture: Some(half), alpha_cutoff: Some(0.5), ..Default::default() });
    let sheet = DrawItem { transform: Mat4::from_translation(Vec3::new(10.0, 10.0, 0.0)), casts_shadow: true, ..sheet };
    let mut env = dark();
    env.sun = Some(Sun { direction: Vec3::new(1.0, 1.0, 0.0), color: Vec3::ONE });
    env.shadow = Some(Shadow::Sun { radius: 14.0, strength: 1.0 });
    let s = t.shoot(&env, &[floor, sheet]);
    assert_eq!(s.sum(-2.5, 0.0), 0, "below the solid half");
    assert!(s.sum(2.5, 0.0) > 200, "below the hole");
}

#[test]
fn blob_shadow_darkens_its_disk_only() {
    let mut t = Rig::new();
    let floor = t.floor(MaterialDesc::default());
    let plain = t.shoot(&Environment::default(), &[floor]);
    t.draws.push_blob(BlobShadow { position: Vec3::ZERO, normal: Vec3::Y, radius: 1.0, strength: 0.8 }).unwrap();
    let s = t.finish(&Environment::default());
    assert_eq!(t.r.stats().blobs, 1);
    assert!(s.sum(0.0, 0.0) < plain.sum(0.0, 0.0) * 7 / 10);
    assert_eq!(s.sum(1.2, 0.0), plain.sum(1.2, 0.0));
}

#[test]
fn lightmap_layers_dim_separately_and_rectangles_are_respected() {
    let mut t = Rig::new();
    let (red, blue, none) = (rgb9e5(Vec3::X * 0.5), rgb9e5(Vec3::Z * 0.5), 0);
    // 4x2 texels: the left half belongs to our floor. Its left column is red, its right column blue.
    let row0 = [red, none, rgb9e5(Vec3::splat(100.0)), rgb9e5(Vec3::splat(100.0))];
    let row1 = [none, blue, rgb9e5(Vec3::splat(100.0)), rgb9e5(Vec3::splat(100.0))];
    let color = [row0, row0, row1, row1].concat();
    let desc = LightmapDesc { width: 4, height: 2, pages: 1, layers: 2, color: &color, direction: None };
    let handle = t.r.create_lightmap(&desc).unwrap();
    let lightmap = Some(handle);
    let floor = t.floor(MaterialDesc::default());
    // Texel centers 0.5 and 1.5 of 4 across.
    let baked = Baked::Lightmap { page: 0, scale: Vec2::new(0.25, 0.0), offset: Vec2::new(0.125, 0.5) };
    let floor = DrawItem { baked, ..floor };
    let mut shot = |intensity| t.shoot(&Environment { lightmap, lightmap_intensity: intensity, ..dark() }, &[floor]);
    let both = shot([1.0, 1.0]);
    let (left, right) = (both.at(-4.9, 0.0), both.at(4.9, 0.0));
    assert!(left[0] > 100 && left[2] < 20 && right[2] > 100 && right[0] < 20, "{left:?} {right:?}");
    let (first, second, dim, off) = (shot([1.0, 0.0]), shot([0.0, 1.0]), shot([0.3, 0.0]), shot([0.0, 0.0]));
    assert_eq!((first.sum(4.9, 0.0) < 10, second.sum(-4.9, 0.0) < 10, off.sum(-4.9, 0.0)), (true, true, 0));
    assert!(dim.sum(-4.9, 0.0) < first.sum(-4.9, 0.0) && dim.sum(-4.9, 0.0) > 0);

    // A stale lightmap gives no baked light and no crash.
    t.r.destroy_lightmap(handle).unwrap();
    assert_eq!(t.shoot(&Environment { lightmap, ..dark() }, &[floor]).sum(-4.9, 0.0), 0);
}

#[test]
fn normal_maps_react_to_lights_and_to_baked_direction() {
    let mut t = Rig::new();
    // Left half leans to -x, right half to +x.
    let bumps = t.texture(2, false, |x, _| if x == 0 { [38, 128, 218, 255] } else { [218, 128, 218, 255] });
    let flat = t.texture(1, false, |_, _| [128, 128, 255, 255]);
    let map = |texture| MaterialDesc { normal_map: Some(NormalMap { texture, strength: 1.0 }), ..Default::default() };
    let (bumped, level, plain) = (t.floor(map(bumps)), t.floor(map(flat)), t.floor(MaterialDesc::default()));

    let env = Environment { sun: Some(Sun { direction: Vec3::new(1.0, 1.0, 0.0), color: Vec3::ONE }), ..dark() };
    let (s, reference) = (t.shoot(&env, &[bumped]), t.shoot(&env, &[plain]));
    assert!(s.sum(2.5, 0.0) > s.sum(-2.5, 0.0) + 100, "the side leaning to the light is brighter");
    assert!(t.shoot(&env, &[level]).differing(&reference, 3) == 0, "a flat map changes nothing");

    let color = [rgb9e5(Vec3::splat(0.4))];
    let direction = [light_direction(Vec3::new(1.0, 1.0, 0.0), 1.0)];
    let desc = LightmapDesc { width: 1, height: 1, pages: 1, layers: 1, color: &color, direction: Some(&direction) };
    let lightmap = Some(t.r.create_lightmap(&desc).unwrap());
    let baked = Baked::Lightmap { page: 0, scale: Vec2::ZERO, offset: Vec2::splat(0.5) };
    let env = Environment { lightmap, ..dark() };
    let s = t.shoot(&env, &[DrawItem { baked, ..bumped }]);
    assert!(s.sum(2.5, 0.0) > s.sum(-2.5, 0.0) + 60, "baked light has a direction too");
    let reference = t.shoot(&env, &[DrawItem { baked, ..plain }]);
    assert!(t.shoot(&env, &[DrawItem { baked, ..level }]).differing(&reference, 3) == 0);
}

#[test]
fn bc5_normals_match_the_uncompressed_map() {
    let mut t = Rig::new();
    // X = 218, Y = 128 in every texel; blue is wrong on purpose, because Z is rebuilt.
    let rgba = t.texture(4, false, |_, _| [218, 128, 0, 255]);
    let block = [[218, 218, 0, 0, 0, 0, 0, 0], [128, 128, 0, 0, 0, 0, 0, 0]].concat();
    let data = TextureData::Blocks { format: BlockFormat::Bc5, mips: 1, layers: &[&block] };
    let desc = TextureArrayDesc { width: 4, height: 4, data, srgb: false };
    let bc5 = Texture { array: t.r.create_texture_array(&desc).unwrap(), layer: 0 };
    let env = Environment { sun: Some(Sun { direction: Vec3::new(1.0, 1.0, 0.0), color: Vec3::ONE }), ..dark() };
    let [a, b] = [rgba, bc5].map(|texture| {
        let normal_map = Some(NormalMap { texture, strength: 1.0 });
        let floor = t.floor(MaterialDesc { normal_map, ..Default::default() });
        t.shoot(&env, &[floor])
    });
    assert!(a.sum(0.0, 0.0) > 200);
    assert_eq!(a.differing(&b, 2), 0);
}

#[test]
fn probes_light_each_side_with_its_own_color() {
    let mut t = Rig::new();
    let side = |v: Vec3| rgb9e5(v * 0.5);
    let probe = [side(Vec3::X), side(Vec3::Y), side(Vec3::Z), 0, 0, 0];
    let grid = ProbeGrid { origin: Vec3::ZERO, spacing: Vec3::ONE, counts: UVec3::ONE, probes: &[probe] };
    let baked = Baked::Probe(grid.sample(Vec3::splat(7.0)));
    let floor = t.floor(MaterialDesc::default());
    let up = t.shoot(&dark(), &[DrawItem { baked, ..floor }]).at(0.0, 0.0);
    assert!(up[2] > 100 && up[0] < 10 && up[1] < 10, "up sees the +y color, got {up:?}");
}

#[test]
fn fog_ends_in_the_color_of_the_sky_behind_it() {
    let mut t = Rig::new();
    let floor = t.floor(MaterialDesc { base_color: [0.9, 0.1, 0.1], ..Default::default() });
    // Looking level across a 10 km floor: the horizon is in the middle of the picture.
    let floor = DrawItem { transform: Mat4::from_scale(Vec3::splat(1000.0)), ..floor };
    t.camera = Camera::perspective(Vec3::Y * 2.0, Vec3::new(0.0, 2.0, -1.0), Vec3::Y, 1.0, 1.0, 0.1, 1e4);
    let sky = Some(Sky {
        zenith: Vec3::new(0.0, 0.05, 0.4),
        horizon: Vec3::new(0.3, 0.2, 0.25),
        texture: None,
        stars: 0.0,
        moon: None,
    });
    let env = Environment { sky, ..Default::default() };
    let clear = t.shoot(&env, &[floor]);
    let fog = Some(Fog { density: 0.05, falloff: 0.0, height: 0.0 });
    let foggy = t.shoot(&Environment { fog, ..env }, &[floor]);
    // One pixel above and below the horizon.
    let (above, below) = (foggy.at(0.0, -0.12), foggy.at(0.0, 0.12));
    for c in 0..3 {
        assert!((above[c] - below[c]).abs() <= 4, "sky {above:?}, fogged floor {below:?}");
    }
    assert!((clear.at(0.0, 0.12)[0] - above[0]).abs() > 20, "without fog the edge shows");
    // The nearest floor is hardly touched, and the sky itself not at all.
    assert!((foggy.at(0.0, 4.9)[0] - clear.at(0.0, 4.9)[0]).abs() < 40);
    assert_eq!(foggy.at(0.0, -4.0), clear.at(0.0, -4.0));
    assert!(clear.at(0.0, -4.9)[2] > clear.at(0.0, -0.2)[2], "bluer towards the zenith");
}

#[test]
fn sky_texture_moon_and_stars_are_where_they_belong() {
    let mut t = Rig::new();
    t.camera = Camera::perspective(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y, 1.5, 1.0, 0.1, 100.0);
    // Left of -z red, right of it green.
    let texels: Vec<u32> =
        (0..64 * 32).map(|i| rgb9e5(if i % 64 < 32 { Vec3::X * 0.5 } else { Vec3::Y * 0.5 })).collect();
    let texture = Some(t.r.create_sky_texture((64, 32), &texels).unwrap());
    let moon = Some(Moon { direction: Vec3::new(0.0, 0.5, -1.0), color: Vec3::ONE, radius: 0.1 });
    let sky = Sky { zenith: Vec3::ZERO, horizon: Vec3::ZERO, texture, stars: 0.0, moon };
    let s = t.shoot(&Environment { sky: Some(sky), ..dark() }, &[]);
    let (left, right) = (s.at(-3.0, -1.0), s.at(3.0, -1.0));
    assert!(left[0] > 100 && left[1] < 20 && right[1] > 100 && right[0] < 20, "{left:?} {right:?}");
    // tan(up) = 0.5 of tan(0.75) = 0.93 half height: 2.7 m above the middle on our scale.
    let disk = s.at(0.0, -2.68);
    assert!(disk.iter().all(|&c| c > 150), "{disk:?}");
    let stars = |stars| Environment { sky: Some(Sky { texture: None, moon: None, stars, ..sky }), ..dark() };
    let night = t.shoot(&stars(0.0), &[]);
    let lit = t.shoot(&stars(1.0), &[]).differing(&night, 20);
    assert!((5..400).contains(&lit), "{lit} star pixels");
}

#[test]
fn reflective_materials_mirror_the_cubemap_and_catch_highlights() {
    let mut t = Rig::new();
    let faces: Vec<u32> = (0..6 * 4).map(|i| rgb9e5(if i / 4 == 2 { Vec3::Y } else { Vec3::ZERO })).collect();
    let reflection = Some(t.r.create_cubemap(2, &faces).unwrap());
    let gloss = |roughness| Some(Reflective { metallic: 1.0, roughness });
    let mirror = t.floor(MaterialDesc { reflective: gloss(0.0), ..Default::default() });
    let up = t.shoot(&Environment { reflection, ..dark() }, &[mirror]).at(0.0, 0.0);
    assert!(up[1] > 100 && up[0] < 10, "looking down shows what is above: {up:?}");
    assert_eq!(t.shoot(&dark(), &[mirror]).sum(0.0, 0.0), 0);

    let shiny = t.floor(MaterialDesc { reflective: gloss(0.3), ..Default::default() });
    let mut env = dark();
    env.lights[0] = Some(lamp(Vec3::new(0.0, 3.0, 0.0), 30.0, 10.0));
    let s = t.shoot(&env, &[shiny]);
    assert!(s.sum(0.0, 0.0) > 3 * s.sum(3.0, 0.0), "highlight in the middle");
}

#[test]
fn material_options_do_what_they_say() {
    let mut t = Rig::new();
    let env = Environment::default();
    let checker = t.texture(8, true, |x, y| if (x + y) % 2 == 0 { [255, 255, 255, 255] } else { [20, 20, 20, 0] });
    let base = MaterialDesc { texture: Some(checker), ..Default::default() };
    let plain_item = t.floor(base);
    let plain = t.shoot(&env, &[plain_item]);

    let holes = t.floor(MaterialDesc { alpha_cutoff: Some(0.5), ..base });
    let s = t.shoot(&Environment { background: Vec3::X, ..env }, &[holes]);
    assert!(s.at(0.6, 1.8)[0] > 100 && s.at(0.6, 1.8)[1] < 30, "background through the hole");

    let glow = t.floor(MaterialDesc { emissive: [0.0, 0.5, 0.0], ..Default::default() });
    let s = t.shoot(&dark(), &[glow]).at(0.0, 0.0);
    assert!(s[1] > 100 && s[0] == 0, "{s:?}");
    let window = t.texture(2, true, |x, _| if x == 0 { [255; 4] } else { [0, 0, 0, 255] });
    let half = t.floor(MaterialDesc { emissive: [0.5; 3], emissive_texture: Some(window), ..Default::default() });
    let s = t.shoot(&dark(), &[half]);
    assert!(s.sum(-2.5, 0.0) > 200 && s.sum(2.5, 0.0) == 0);

    // Flow map pointing right.
    let right = t.texture(1, false, |_, _| [255, 128, 0, 255]);
    let flowing = |strength| MaterialDesc { flow: Some(Flow { map: right, speed: 1.0, strength }), ..base };
    let moving = t.floor(flowing(0.4));
    let [early, late, looped] = [0.2, 0.6, 1.2].map(|time| t.shoot(&Environment { time, ..env }, &[moving]));
    assert!(early.differing(&late, 10) > 2000);
    assert!(early.differing(&looped, 3) == 0, "repeats after 1 / speed seconds");

    let wind = Some(Wind { strength: 0.3, speed: 2.0 });
    let (m, windy) = (t.material(MaterialDesc::default()), t.material(MaterialDesc { wind, ..Default::default() }));
    t.camera = Camera::perspective(Vec3::new(0.0, 1.0, 5.0), Vec3::Y, Vec3::Y, 0.8, 1.0, 0.1, 100.0);
    // Mesh from y = 0 to 2, so its root stands still.
    let post = Mat4::from_translation(Vec3::Y) * Mat4::from_scale(Vec3::new(0.2, 2.0, 0.2));
    let (calm, blown) = (DrawItem::new(t.cube, m, post), DrawItem::new(t.cube, windy, post));
    let at = |t: &mut Rig, item, time| t.shoot(&Environment { time, ..env }, &[item]);
    assert_eq!(at(&mut t, calm, 0.0).differing(&at(&mut t, calm, 1.0), 0), 0);
    assert!(at(&mut t, blown, 0.0).differing(&at(&mut t, blown, 1.0), 10) > 20);

    // One quad of 10 x 10 m, seen at a slant.
    let slab = Mat4::from_scale(Vec3::new(10.0, 1.0, 10.0));
    let m = t.material(base);
    let clean = DrawItem::new(t.cube, m, slab);
    t.camera = Camera::perspective(Vec3::new(0.3, 2.0, 5.2), Vec3::ZERO, Vec3::Y, 0.8, 1.0, 0.1, 100.0);
    for (snap, affine) in [(true, false), (false, true)] {
        let retro = DrawItem { material: t.material(MaterialDesc { snap, affine, ..base }), ..clean };
        let changed = t.shoot(&env, &[retro]).differing(&t.shoot(&env, &[clean]), 10);
        assert!((20..12_000).contains(&changed), "snap {snap}, affine {affine}: {changed} pixels");
    }
    assert!(plain.sum(0.6, 0.6) != plain.sum(1.8, 0.6));
}

#[test]
fn custom_shader_gets_its_inputs_and_is_timed() {
    let dir = std::env::temp_dir().join(format!("story_engine_lighting_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("stripes.glsl");
    std::fs::write(
        &source,
        "void material(in MaterialIn m, inout MaterialOut o) {
            o.base_color = tex(1, m.uv).rgb;
            o.emissive = vec3(0.0, m.params[7] * step(0.0, m.world_pos.x), m.time);
            o.alpha = m.uv.y;
        }",
    )
    .unwrap();
    let shader = CustomShader::compile(&source).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let mut t = Rig::with(vec![shader]);
    let id = t.r.custom_shader("stripes").unwrap();
    assert_eq!(t.r.custom_shader("other"), None);
    let red = t.texture(1, true, |_, _| [255, 0, 0, 255]);
    let params = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5];
    let custom = Some(Custom { shader: id, textures: [None, Some(red), None, None], params });
    let floor = t.floor(MaterialDesc { custom, alpha_cutoff: Some(0.25), ..Default::default() });
    let env = Environment { time: 0.25, background: Vec3::ZERO, ..Default::default() };
    let s = t.shoot(&env, &[floor]);
    let (left, right) = (s.at(-3.0, 3.0), s.at(3.0, 3.0));
    assert!(left[0] > 100 && left[1] < 30 && right[1] > 80 && right[2] > 80, "{left:?} {right:?}");
    assert_eq!(s.sum(-3.0, -4.0), 0, "alpha below the cutoff");
    for _ in 0..3 {
        t.shoot(&env, &[floor]);
    }
    let times = t.r.take_gpu_times().unwrap();
    assert!(times.custom_ms[0] > 0.0 && times.custom_ms[1] == 0.0);

    let texture = Some(red);
    let both = MaterialDesc { custom, texture, ..Default::default() };
    assert_eq!(t.r.create_material(&both).unwrap_err().info.code, "E0403");
    let twice = RenderConfig { pipeline_cache: None, ..Default::default() };
    let same =
        CustomShader::compile(&write_temp("same", "void material(in MaterialIn m, inout MaterialOut o) {}")).unwrap();
    let twice = RenderConfig { custom_shaders: vec![same.clone(), same], ..twice };
    assert_eq!(Renderer::headless(SIZE, &twice).err().unwrap().info.code, "E0413");
}

fn write_temp(name: &str, text: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("story_engine_{name}_{}.glsl", std::process::id()));
    std::fs::write(&path, text).unwrap();
    path
}
