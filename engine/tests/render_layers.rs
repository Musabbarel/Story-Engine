//! UI, skinned characters, held items, bloom, color table, detail levels and particles, checked on headless
//! pictures. Needs a Vulkan 1.3 GPU.

use glam::{Mat4, UVec3, Vec2, Vec3};
use story_engine::anim::{Palette, Player, SkinMatrix, Update};
use story_engine::core::measure::Scopes;
use story_engine::core::{event::EventQueue, pool::WhenFull};
use story_engine::particles::{Batches, Instance};
use story_engine::render::models::{Model, person, person_actions};
use story_engine::render::*;
use story_engine::ui::{self, Align, DEFAULT_FONT, Font, Image, Rect, Size, Ui};

const SIZE: (u32, u32) = (1280, 720);

fn camera(r: &Renderer) -> Camera {
    Camera::perspective(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y, 1.0, r.aspect(), 0.1, 100.0)
}

/// Number of bytes that differ by more than `tolerance`, and the largest difference.
fn compare(a: &[u8], b: &[u8], tolerance: u8) -> (usize, u8) {
    let diffs = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b));
    diffs.fold((0, 0), |(n, max), d| (n + usize::from(d > tolerance), max.max(d)))
}

#[test]
fn ui_pass_matches_the_cpu_rasteriser() {
    let config = RenderConfig { pipeline_cache: None, ..RenderConfig::default() };
    let mut r = Renderer::headless(SIZE, &config).unwrap();
    let mut ui = Ui::new(Font::load(DEFAULT_FONT, SIZE.1, false).unwrap(), SIZE.0, 1024);
    ui.crosshair();
    ui.prompt("[E]  Pasaportu ver", 0.65);
    ui.subtitle(Some("Nöbetçi"), ["Işığı söndür, Çağrı.", "Öğleden sonra görüşürüz."]);
    ui.timings(60, &[("Fizik", 0.52), ("Çizim", 2.15)]);
    let old = ui.set_clip(Rect(900., 200., 200., 60.));
    ui.text(Rect(850., 190., 700., 60.), "kırpılmış yazı ğüşiöç", Size::Body, Align::Left, [240, 90, 40, 200]);
    ui.rect(Rect(860., 230., 100., 80.), 30., [40, 200, 90, 128]);
    ui.set_clip(old);
    let rgba: Vec<u8> = (0..64u8).flat_map(|i| [i * 4, 255 - i * 3, 90, 128 + i]).collect();
    let image = Image { rgba: &rgba, width: 8, height: 8 };
    ui.nine_slice(1, Rect(1300., 500., 300., 200.), 40., 0.25, [255, 220, 200, 230]);
    ui.nine_slice(9, Rect(1300., 800., 60., 60.), 0., 0., ui::WHITE);
    ui.check().unwrap();
    r.set_ui_textures(&ui.font, &[image]).unwrap();

    let (camera, draws, mut scopes) = (camera(&r), DrawList::with_capacity(0), Scopes::default());
    let env = Environment { background: Vec3::new(0.1, 0.02, 0.2), ..Environment::default() };
    r.post.dither = 0.0;
    r.draw(SIZE, &camera, &env, &draws, &Layers::default(), &mut scopes).unwrap();
    let bare = r.read_pixels().unwrap();
    assert!(bare.as_chunks::<4>().0.iter().all(|p| *p == [bare[0], bare[1], bare[2], 255]));

    let layers = Layers { ui: Some(&ui), ..Layers::default() };
    r.draw(SIZE, &camera, &env, &draws, &layers, &mut scopes).unwrap();
    let gpu = r.read_pixels().unwrap();
    let cpu = ui.raster([bare[0], bare[1], bare[2], 255], &[image]);
    let (off, max) = compare(&gpu, &cpu, 1);
    assert_eq!(off, 0, "largest difference {max}");
    assert!(compare(&gpu, &bare, 8).0 > 100_000, "the UI is in the picture");
    assert_eq!(validation_messages(), 0);

    // Too many quads: refused, and the next frame is fine.
    let small = RenderConfig { pipeline_cache: None, max_ui_quads: 3, ..RenderConfig::default() };
    let mut r = Renderer::headless(SIZE, &small).unwrap();
    let e = r.draw(SIZE, &camera, &env, &draws, &layers, &mut scopes).unwrap_err();
    assert_eq!(e.info.code, "E0404");
    r.draw(SIZE, &camera, &env, &draws, &Layers::default(), &mut scopes).unwrap();
}

/// 1:1 output without dither, so that pictures can be compared.
struct Rig {
    r: Renderer,
    draws: DrawList,
    scopes: Scopes,
}

const SMALL: (u32, u32) = (256, 256);

impl Rig {
    fn new() -> Self {
        let config = RenderConfig { pipeline_cache: None, internal_size: SMALL, ..RenderConfig::default() };
        let mut r = Renderer::headless(SMALL, &config).unwrap();
        r.post.dither = 0.0;
        r.post.color_levels = 256;
        Self { r, draws: DrawList::with_capacity(64), scopes: Scopes::default() }
    }

    fn plain(&mut self, base_color: [f32; 3]) -> MaterialHandle {
        self.r.create_material(&MaterialDesc { base_color, unlit: true, ..Default::default() }).unwrap()
    }

    fn boxed(&mut self, half: Vec3) -> MeshHandle {
        let (v, i) = scene::build_box_mesh(half, Vec2::ONE);
        self.r.create_mesh(&v, &i).unwrap()
    }

    fn shoot(&mut self, camera: &Camera, env: &Environment, layers: &Layers<'_>) -> Vec<u8> {
        self.r.draw(SMALL, camera, env, &self.draws, layers, &mut self.scopes).unwrap();
        assert_eq!(validation_messages(), 0);
        self.r.read_pixels().unwrap()
    }
}

fn black() -> Environment {
    Environment { background: Vec3::ZERO, ..Environment::default() }
}

fn look(eye: Vec3, target: Vec3) -> Camera {
    Camera::perspective(eye, target, Vec3::Y, 1.0, 1.0, 0.1, 100.0)
}

fn pixel(p: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * SMALL.0 + x) * 4) as usize;
    [p[i], p[i + 1], p[i + 2]]
}

fn lit_pixels(p: &[u8]) -> usize {
    p.as_chunks::<4>().0.iter().filter(|p| p[0].max(p[1]).max(p[2]) > 8).count()
}

/// The CPU reference: moves the vertices as docs/ai/animation.md says.
fn skinned(m: &Model, bones: &[SkinMatrix]) -> Vec<Vertex> {
    let turn = |p: Vec3, w: f32, s: &SkinVertex| {
        let mut out = Vec3::ZERO;
        for (&j, &weight) in s.joints.iter().zip(&s.weights) {
            let rows = bones[usize::from(j)].map(glam::Vec4::from);
            out += Vec3::from(rows.map(|r| r.dot(p.extend(w)))) * f32::from(weight) / 255.0;
        }
        out
    };
    let vertex = |(v, s): (&Vertex, &SkinVertex)| {
        let n = Vec3::new(v.normal[0].into(), v.normal[1].into(), v.normal[2].into()) / 127.0;
        let normal = Vertex::new(Vec3::ZERO, turn(n, 0.0, s), Vec2::ZERO, Vec2::ZERO).normal;
        Vertex { pos: turn(Vec3::from_array(v.pos), 1.0, s).to_array(), normal, ..*v }
    };
    m.vertices.iter().zip(&m.skin).map(vertex).collect()
}

#[test]
fn skinned_characters_match_cpu_skinning_also_in_their_shadow() {
    let mut t = Rig::new();
    let model = person();
    // A rigid mesh before it, so that the offsets into the shared buffers are not 0.
    let floor = t.boxed(Vec3::new(4.0, 0.02, 4.0));
    let low = coarse_indices(&model.vertices, &model.indices);
    assert!(!low.is_empty());
    let desc = MeshDesc { vertices: &model.vertices, indices: &model.indices, skin: &model.skin, low_indices: &low };
    let spare = t.r.create_mesh_with(&desc).unwrap();
    let mesh = t.r.create_mesh_with(&desc).unwrap();
    assert!(t.r.destroy_mesh(spare).unwrap());
    let material = t.r.create_material(&MaterialDesc::default()).unwrap();
    let mut env = black();
    env.sun = Some(Sun { direction: Vec3::new(1.0, 1.5, -0.6), color: Vec3::splat(0.8) });
    env.shadow = Some(Shadow::Sun { radius: 3.0, strength: 1.0 });
    let camera = look(Vec3::new(-1.6, 1.7, -2.6), Vec3::Y * 0.8);

    let mut events = EventQueue::new(4, WhenFull::Reject);
    let mut player = Player::new(0, person_actions().action("walk").unwrap());
    let mut palettes: Vec<Palette> = (0..MAX_POSES).map(|_| Palette::default()).collect();
    for p in &mut palettes {
        (0..5).for_each(|_| player.step(Update::Full, &mut events));
        player.render(1.0, p);
    }
    let place = Mat4::from_rotation_y(0.4) * Mat4::from_scale(Vec3::splat(1.1));
    // The last of all poses; a wrong bone offset would show another one.
    for which in [MAX_POSES - 1, 4] {
        t.draws.clear();
        t.draws.push(DrawItem::new(floor, material, Mat4::IDENTITY)).unwrap();
        let ids: Vec<PoseId> = palettes.iter().map(|p| t.draws.push_pose(p).unwrap()).collect();
        assert_eq!(t.draws.push_pose(&palettes[0]).unwrap_err().info.code, "E0404");
        let item = DrawItem { casts_shadow: true, ..DrawItem::new(mesh, material, place) };
        t.draws.push(DrawItem { pose: Some(ids[which]), ..item }).unwrap();
        let gpu = t.shoot(&camera, &env, &Layers::default());
        let stats = t.r.stats();
        assert_eq!((stats.rejected, stats.shadow_casters, stats.poses), (0, 1, MAX_POSES as u32));

        let posed = skinned(&model, palettes[which].rows());
        let rigid = t.r.create_mesh(&posed, &model.indices).unwrap();
        t.draws.clear();
        t.draws.push(DrawItem::new(floor, material, Mat4::IDENTITY)).unwrap();
        t.draws.push(DrawItem { mesh: rigid, ..item }).unwrap();
        let cpu = t.shoot(&camera, &env, &Layers::default());
        // Rounding may move an edge by one pixel here and there.
        let (off, _) = compare(&gpu, &cpu, 3);
        assert!(off < 60, "{off} bytes differ");

        // In the pose it was made in it looks different, so the test sees the pose.
        t.draws.clear();
        t.draws.push(DrawItem::new(floor, material, Mat4::IDENTITY)).unwrap();
        t.draws.push(item).unwrap();
        assert!(compare(&t.shoot(&camera, &env, &Layers::default()), &cpu, 3).0 > 2000);
    }

    // Bounds follow the pose: a bone moved 50 m away takes the mesh out of view, and back into it.
    let far = |offset: Vec3| {
        let mut p = Palette::default();
        player.render(1.0, &mut p);
        (p, Mat4::from_translation(offset))
    };
    let (palette, away) = far(Vec3::X * 50.0);
    t.draws.clear();
    let pose = Some(t.draws.push_pose(&palette).unwrap());
    t.draws.push(DrawItem { pose, ..DrawItem::new(mesh, material, away) }).unwrap();
    t.draws.push(DrawItem { pose, ..DrawItem::new(mesh, material, Mat4::IDENTITY) }).unwrap();
    // A rigid mesh with a pose, and a pose id of an older list.
    t.draws.push(DrawItem { pose, ..DrawItem::new(floor, material, Mat4::IDENTITY) }).unwrap();
    t.shoot(&camera, &env, &Layers::default());
    let s = t.r.stats();
    assert_eq!((s.culled, s.instances, s.rejected), (1, 1, 1));
}

#[test]
fn bad_skins_are_refused() {
    let mut t = Rig::new();
    let (vertices, indices) = scene::build_box_mesh(Vec3::ONE, Vec2::ONE);
    let mut code = |skin: &[SkinVertex], low_indices: &[u32]| {
        let desc = MeshDesc { vertices: &vertices, indices: &indices, low_indices, skin };
        t.r.create_mesh_with(&desc).unwrap_err().info.code
    };
    let good = SkinVertex { joints: [0; 4], weights: [255, 0, 0, 0] };
    assert_eq!(code(&[good; 23], &[]), "E0401");
    assert_eq!(code(&[SkinVertex { weights: [200, 0, 0, 0], ..good }; 24], &[]), "E0401");
    assert_eq!(code(&[SkinVertex { joints: [48, 0, 0, 0], ..good }; 24], &[]), "E0401");
    assert_eq!(code(&[], &[0, 1]), "E0401");
    assert_eq!(code(&[], &[0, 1, 24]), "E0401");
}

#[test]
fn held_items_never_clip_into_walls_keep_their_field_of_view_and_cast_no_shadow() {
    let mut t = Rig::new();
    let (wall, item) = (t.boxed(Vec3::new(2.0, 2.0, 0.1)), t.boxed(Vec3::splat(0.05)));
    let (red, green) = (t.plain([1.0, 0.0, 0.0]), t.plain([0.0, 1.0, 0.0]));
    // The wall is 0.3 m away, the item 0.5 m.
    let wall = DrawItem::new(wall, red, Mat4::from_translation(Vec3::Z * -0.4));
    let item = DrawItem::new(item, green, Mat4::from_translation(Vec3::Z * -0.5));
    let mut shoot = |held: bool, camera: &Camera| {
        t.draws.clear();
        t.draws.push(wall).unwrap();
        t.draws.push(DrawItem { held, casts_shadow: true, ..item }).unwrap();
        let mut env = black();
        env.sun = Some(Sun { direction: Vec3::ONE, color: Vec3::ONE });
        env.shadow = Some(Shadow::Sun { radius: 5.0, strength: 1.0 });
        let p = t.shoot(camera, &env, &Layers::default());
        let green = p.as_chunks::<4>().0.iter().filter(|p| p[1] > 100).count();
        (green, pixel(&p, 128, 128), t.r.stats().shadow_casters)
    };
    let camera = look(Vec3::ZERO, Vec3::NEG_Z);
    let (hidden, middle, casters) = shoot(false, &camera);
    assert!(hidden == 0 && middle[0] > 100 && casters == 1);
    let (seen, middle, casters) = shoot(true, &camera);
    assert!(middle[1] > 100 && casters == 0);
    // Front face: 0.1 m at 0.45 m, 256 pixels = 2 tan(0.5).
    let side = 0.1 / 0.45 * 128.0 / 0.5f32.tan();
    assert!((seen as f32 - side * side).abs() < 2.0 * side, "{seen}");
    let (narrow, ..) = shoot(true, &camera.with_held_fov(0.5));
    let ratio = (0.5f32.tan() / 0.25f32.tan()).powi(2);
    assert!((narrow as f32 / seen as f32 / ratio - 1.0).abs() < 0.05, "{narrow} and {seen}");
}

#[test]
fn small_objects_use_the_coarse_level_without_flicker() {
    let mut t = Rig::new();
    let (v, i) = scene::build_curved_patch_mesh(2000);
    let low = coarse_indices(&v, &i);
    let mesh = MeshDesc { vertices: &v, indices: &i, low_indices: &low, ..MeshDesc::default() };
    let mesh = t.r.create_mesh_with(&mesh).unwrap();
    let white = t.plain([1.0; 3]);
    let mut frame = |eye: Vec3, turn: f32, pixels: f32| {
        t.draws.clear();
        t.draws.push(DrawItem::new(mesh, white, Mat4::IDENTITY)).unwrap();
        t.r.lod_pixels = pixels;
        let camera = look(eye, eye + Vec3::new(turn, 0.0, -1.0));
        let p = t.shoot(&camera, &black(), &Layers::default());
        let s = t.r.stats();
        assert_eq!(s.triangles as usize, if s.low_detail == 1 { low.len() } else { i.len() } / 3);
        (s.low_detail, lit_pixels(&p))
    };
    // Diameter 2.3 m, 234 pixels per meter at 1 m.
    let limit = 60.0;
    let at = |z: f32| Vec3::Z * z;
    assert_eq!((frame(at(5.0), 0.0, limit).0, frame(at(14.0), 0.0, limit).0), (0, 1));
    assert_eq!((frame(at(14.0), 0.0, 0.0).0, frame(at(5.0), 0.0, 1e9).0), (0, 1));
    // Both levels cover the same picture.
    let (full, coarse) = (frame(at(9.0), 0.0, 0.0).1 as f32, frame(at(9.0), 0.0, 1e9).1 as f32);
    assert!((coarse / full - 1.0).abs() < 0.06, "{full} and {coarse}");
    // Find the switch, then sway 10 cm around it and turn: one level all the time.
    let edge = (0..200).map(|k| 5.0 + k as f32 * 0.05).find(|&z| frame(at(z), 0.0, limit).0 == 1).unwrap();
    let start = frame(at(edge + 1.0), 0.0, limit).0;
    assert_eq!(start, 1);
    let first = frame(at(edge), 0.0, limit).0;
    for k in 0..60 {
        let sway = Vec3::new(0.0, 0.03, 0.1) * (k as f32 * 0.7).sin();
        assert_eq!(frame(at(edge) + sway, 0.1 * (k as f32 * 0.3).sin(), limit).0, first, "step {k}");
    }
}

#[test]
fn particles_blend_add_and_fade_softly_at_surfaces() {
    let mut t = Rig::new();
    let data = TextureData::Rgba8 { layers: 2, pixels: &[[255; 4], [255, 255, 255, 0]].concat(), generate_mips: false };
    let sprites = t.r.create_texture_array(&TextureArrayDesc { width: 1, height: 1, data, srgb: true }).unwrap();
    let (wall, gray) = (t.boxed(Vec3::new(9.0, 9.0, 0.5)), t.plain([0.2; 3]));
    let one = |x: f32, z: f32, colour: [u8; 4], layer: u32| Instance {
        position: [x, 0.0, z],
        size: 1.0,
        rotation: 0.0,
        colour,
        layer,
    };
    let camera = look(Vec3::ZERO, Vec3::NEG_Z);
    let mut shoot = |alpha: &[Instance], additive: &[Instance], wall_z: f32| {
        t.draws.clear();
        t.draws.push(DrawItem::new(wall, gray, Mat4::from_translation(Vec3::Z * (wall_z - 0.5)))).unwrap();
        let batches = Batches { alpha, additive };
        let particles = Some(ParticleLayer { batches: &batches, sprites });
        let layers = Layers { particles, ..Layers::default() };
        let p = t.shoot(&camera, &black(), &layers);
        assert_eq!(t.r.stats().particles as usize, alpha.len() + additive.len());
        pixel(&p, 128, 128)
    };
    let bare = shoot(&[], &[], -9.0);
    let black = [0, 0, 0, 255];
    assert_eq!(shoot(&[one(0.0, -4.0, black, 0)], &[], -9.0), [0; 3], "opaque alpha covers");
    assert_eq!(shoot(&[], &[one(0.0, -4.0, black, 0)], -9.0), bare, "black light adds nothing");
    let red = shoot(&[], &[one(0.0, -4.0, [255, 0, 0, 128], 0)], -9.0);
    assert!(red[0] > bare[0] + 40 && red[1] == bare[1]);
    assert_eq!(shoot(&[one(0.0, -4.0, black, 1)], &[], -9.0), bare, "layer 1 is transparent");
    assert_eq!(shoot(&[one(0.0, -9.5, black, 0)], &[], -9.0), bare, "behind the wall");
    // 0.25 m before the wall, a quarter of the size: half faded.
    let half = shoot(&[one(0.0, -8.75, black, 0)], &[], -9.0);
    assert!(half[0] > 20 && half[0] < bare[0] - 20, "{half:?} of {bare:?}");
    assert_eq!(shoot(&[one(0.0, -0.05, black, 0)], &[], -9.0), bare, "not in the face");
}

#[test]
fn bloom_glows_around_bright_spots_only_and_color_tables_grade() {
    let mut t = Rig::new();
    let cube = t.boxed(Vec3::splat(0.2));
    let camera = look(Vec3::ZERO, Vec3::NEG_Z);
    let mut shoot = |brightness: f32, bloom: Option<Bloom>, table: Option<ColorTableHandle>| {
        let lamp = t.plain([brightness; 3]);
        t.draws.clear();
        t.draws.push(DrawItem::new(cube, lamp, Mat4::from_translation(Vec3::Z * -4.0))).unwrap();
        t.r.post.bloom = bloom;
        t.r.post.color_table = table;
        t.shoot(&camera, &black(), &Layers::default())
    };
    let on = Some(Bloom::default());
    let (bare, glow) = (shoot(6.0, None, None), shoot(6.0, on, None));
    // The cube covers 24 pixels; the glow reaches further on all sides, and fades.
    for (dx, dy) in [(18, 0), (-18, 0), (0, 18), (0, -18)] {
        let at = |p: &[u8], n: i32| pixel(p, (128 + dx * n) as u32, (128 + dy * n) as u32)[0];
        assert!(at(&bare, 1) == 0 && at(&glow, 1) > 12, "{dx} {dy}: {}", at(&glow, 1));
        assert!(at(&glow, 1) > at(&glow, 2) && at(&glow, 6) == 0);
    }
    assert_eq!(compare(&shoot(0.9, None, None), &shoot(0.9, on, None), 0).0, 0, "below the threshold");

    let mut other = Rig::new();
    let same = other.r.create_color_table(|c| c).unwrap();
    assert!(other.r.destroy_color_table(same).unwrap() && !other.r.destroy_color_table(same).unwrap());
    drop(other);
    let mut table = |grade: fn(Vec3) -> Vec3| t.r.create_color_table(grade).unwrap();
    let (same, swapped) = (table(|c| c), table(|c| Vec3::new(c.z, 1.0 - c.y, c.x * 0.5)));
    let mut shoot = |table| {
        t.r.post = PostSettings { dither: 0.0, color_levels: 256, color_table: table, ..PostSettings::default() };
        let env = Environment { background: Vec3::new(0.3, 0.05, 0.1), ..black() };
        t.shoot(&camera, &env, &Layers::default())
    };
    let (none, same, swapped) = (shoot(None), shoot(Some(same)), shoot(Some(swapped)));
    assert!(compare(&none, &same, 1).0 == 0);
    let ([r, g, b], got) = (pixel(&none, 5, 5), pixel(&swapped, 5, 5));
    let want = [b, 255 - g, r / 2];
    assert!(want.iter().zip(got).all(|(a, b)| a.abs_diff(b) <= 2), "{want:?} {got:?}");
}

#[test]
fn glass_blends_far_to_near_with_fog_particles_and_held_items() {
    let mut t = Rig::new();
    let pane = t.boxed(Vec3::new(1.0, 1.0, 0.01));
    let mut see = |base_color, opacity| {
        let desc = MaterialDesc { base_color, unlit: true, opacity: Some(opacity), ..Default::default() };
        t.r.create_material(&desc).unwrap()
    };
    let (red, blue) = (see([1.0, 0.0, 0.0], 0.5), see([0.0, 0.0, 1.0], 0.5));
    let green = t.plain([0.0, 1.0, 0.0]);
    let data = TextureData::Rgba8 { layers: 1, pixels: &[255; 4], generate_mips: false };
    let sprites = t.r.create_texture_array(&TextureArrayDesc { width: 1, height: 1, data, srgb: true }).unwrap();
    let camera = look(Vec3::ZERO, Vec3::NEG_Z);
    let at = |material, z: f32| DrawItem::new(pane, material, Mat4::from_translation(Vec3::Z * z));
    let env = Environment { ambient_sky: Vec3::ONE, ambient_ground: Vec3::ONE, sun: None, ..black() };
    let mut shoot = |items: &[DrawItem], alpha: &[Instance], additive: &[Instance], env: &Environment| {
        t.draws.clear();
        items.iter().for_each(|&i| t.draws.push(i).unwrap());
        let batches = Batches { alpha, additive };
        let particles = Some(ParticleLayer { batches: &batches, sprites });
        let p = t.shoot(&camera, env, &Layers { particles, ..Layers::default() });
        (pixel(&p, 128, 128), t.r.stats())
    };
    let (near_red, _) = shoot(&[at(red, -2.0), at(blue, -3.0), at(green, -4.0)], &[], &[], &env);
    let (same, stats) = shoot(&[at(green, -4.0), at(blue, -3.0), at(red, -2.0)], &[], &[], &env);
    assert_eq!(near_red, same, "the order of submission does not matter");
    assert_eq!((stats.glass, stats.instances, stats.draw_calls, stats.rejected), (2, 3, 3, 0));
    // 0.5 red over 0.5 blue over green = (0.5, 0.25, 0.25).
    assert!(near_red[0] > near_red[1] + 30 && near_red[1].abs_diff(near_red[2]) <= 1, "{near_red:?}");
    let (near_blue, _) = shoot(&[at(red, -3.0), at(blue, -2.0), at(green, -4.0)], &[], &[], &env);
    assert!(near_blue[2] > near_blue[0] + 30 && near_blue[0].abs_diff(near_blue[1]) <= 1, "{near_blue:?}");
    let (hidden, _) = shoot(&[at(red, -5.0), at(green, -4.0)], &[], &[], &env);
    assert_eq!((hidden[0], hidden[2]), (0, 0), "behind something solid");
    assert_eq!(shoot(&[at(green, -4.0)], &[], &[], &env).1.glass, 0);

    // Particles: before, between and behind two panes, in both lists.
    let puff = |z: f32, colour| Instance { position: [0.0, 0.0, z], size: 0.6, rotation: 0.0, colour, layer: 0 };
    let panes = [at(red, -2.0), at(blue, -4.0)];
    let white = [255; 4];
    let (before, _) = shoot(&panes, &[puff(-1.0, white)], &[], &env);
    assert!(before[0] == before[1] && before[1] == before[2] && before[0] > 150, "{before:?}");
    let (between, _) = shoot(&panes, &[puff(-3.0, white)], &[], &env);
    // Half red over white = (1, 0.5, 0.5), which the tone curve maps to this.
    assert!(between.iter().zip([231, 206, 206]).all(|(a, b)| a.abs_diff(b) <= 3), "{between:?}");
    let (behind, _) = shoot(&panes, &[puff(-5.0, white)], &[], &env);
    assert!(behind[2] > behind[1] + 20 && behind[1] > 60, "{behind:?}");
    // Added light of the same puff: half of it gets through each pane.
    let mut glow = |z| shoot(&panes, &[], &[puff(z, [0, 255, 0, 255])], &env).0[1];
    let (before, between, behind) = (glow(-1.0), glow(-3.0), glow(-5.0));
    assert!(before > between + 20 && between > behind + 20 && behind > 60, "{before} {between} {behind}");

    // Held glass covers everything, near things too.
    let held = DrawItem { held: true, ..at(red, -3.0) };
    let (p, _) = shoot(&[held, at(green, -2.0)], &[puff(-0.8, white)], &[], &env);
    assert!(p.iter().zip([231, 206, 206]).all(|(a, b)| a.abs_diff(b) <= 3), "{p:?}");

    // In dense fog glass has the color of the fog, like anything else, and does not shine through it.
    let fog = Environment {
        background: Vec3::new(0.2, 0.3, 0.4),
        fog: Some(Fog { density: 9.0, falloff: 0.0, height: 0.0 }),
        ..env
    };
    let (clear, _) = shoot(&[], &[], &[], &fog);
    let (p, _) = shoot(&[at(red, -3.0), at(green, -4.0)], &[], &[], &fog);
    assert!(p.iter().zip(clear).all(|(a, b)| a.abs_diff(b) <= 1), "{p:?} {clear:?}");

    // Opacity 0 with a mirror still shows the mirror image; opacity and a custom shader do not combine.
    let cube = t.r.create_cubemap(1, &[rgb9e5(Vec3::splat(0.8)); 6]).unwrap();
    let mirror = Some(Reflective { metallic: 0.0, roughness: 0.05 });
    let desc = MaterialDesc { opacity: Some(0.0), reflective: mirror, ..Default::default() };
    let clear = t.r.create_material(&desc).unwrap();
    t.draws.clear();
    t.draws.push(DrawItem { casts_shadow: true, ..at(clear, -2.0) }).unwrap();
    let sun = Some(Sun { direction: Vec3::Y, color: Vec3::ZERO });
    let shadow = Some(Shadow::Sun { radius: 5.0, strength: 1.0 });
    let p = t.shoot(&camera, &Environment { reflection: Some(cube), sun, shadow, ..black() }, &Layers::default());
    assert!((5..120).contains(&pixel(&p, 128, 128)[0]), "{:?}", pixel(&p, 128, 128));
    assert_eq!(t.r.stats().shadow_casters, 0, "glass casts no shadow");
}

#[test]
fn particles_take_the_light_around_them() {
    let mut t = Rig::new();
    let data = TextureData::Rgba8 { layers: 1, pixels: &[255; 4], generate_mips: false };
    let sprites = t.r.create_texture_array(&TextureArrayDesc { width: 1, height: 1, data, srgb: true }).unwrap();
    let puff = |x| Instance { position: [x, 0.0, -4.0], size: 1.0, rotation: 0.0, colour: [255; 4], layer: 0 };
    // Dark on the left, warm on the right.
    let probes = [[0; 6], [rgb9e5(Vec3::new(0.8, 0.4, 0.1)); 6]];
    let grid = ProbeGrid {
        origin: Vec3::new(-1.0, 0.0, -4.0),
        spacing: Vec3::splat(2.0),
        counts: UVec3::new(2, 1, 1),
        probes: &probes,
    };
    let mut shoot = |env: &Environment, probes, glow: bool| {
        t.r.set_particle_probes(probes);
        t.draws.clear();
        let both = [puff(-1.2), puff(1.2)];
        let batches = Batches { alpha: if glow { &[] } else { &both }, additive: if glow { &both } else { &[] } };
        let particles = Some(ParticleLayer { batches: &batches, sprites });
        let p = t.shoot(&look(Vec3::ZERO, Vec3::NEG_Z), env, &Layers { particles, ..Layers::default() });
        [pixel(&p, 58, 128), pixel(&p, 198, 128)]
    };
    let night = Environment { ambient_sky: Vec3::splat(0.02), ambient_ground: Vec3::ZERO, sun: None, ..black() };
    let day = Environment { ambient_sky: Vec3::splat(0.8), ..night };
    let [left, right] = shoot(&night, Some(grid), false);
    assert!(left[0] < 40 && right[0] > 150 && right[0] > right[2] + 60, "{left:?} {right:?}");
    let (dark, bright) = (shoot(&night, None, false), shoot(&day, None, false));
    assert!(dark[0] == dark[1] && dark[0][0] < 40 && bright[0][0] > 120, "{dark:?} {bright:?}");
    let mut lamp = night;
    let color = Vec3::new(4.0, 0.0, 0.0);
    lamp.lights[2] = Some(Light { position: Vec3::new(1.2, 1.0, -4.0), range: 2.0, color, spot: None });
    let [left, right] = shoot(&lamp, None, false);
    assert!(left == dark[0] && right[0] > 120 && right[1] < 40, "{left:?} {right:?}");
    assert_eq!(shoot(&night, None, true), shoot(&day, None, true), "sparks glow by themselves");
}
