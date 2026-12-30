//! Mirrors and picture sizes, checked on headless pictures. Needs a Vulkan 1.3 GPU.

use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use story_engine::anim::{Palette, Player};
use story_engine::core::measure::{CountingAlloc, Scopes, section_begin, section_end};
use story_engine::render::models::{person, person_actions};
use story_engine::render::*;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const SIZE: (u32, u32) = (256, 256);

struct Rig {
    r: Renderer,
    draws: DrawList,
    scopes: Scopes,
    cube: MeshHandle,
    mirror: MaterialHandle,
    red: MaterialHandle,
    green: MaterialHandle,
}

fn config() -> RenderConfig {
    RenderConfig { pipeline_cache: None, native: true, mirror_scale: 1.0, ..RenderConfig::default() }
}

const PERFECT: Mirror = Mirror { reflectance: 1.0, roughness: 0.0, distortion: 0.0 };

fn rig(config: &RenderConfig) -> Rig {
    let mut r = Renderer::headless(SIZE, config).unwrap();
    r.post.dither = 0.0;
    let (v, i) = scene::build_box_mesh(Vec3::splat(0.5), Vec2::ONE);
    let cube = r.create_mesh(&v, &i).unwrap();
    let mut plain =
        |base_color| r.create_material(&MaterialDesc { base_color, unlit: true, ..Default::default() }).unwrap();
    let (red, green) = (plain([0.8, 0.05, 0.05]), plain([0.05, 0.8, 0.05]));
    let desc = MaterialDesc { base_color: [0.0, 0.0, 1.0], unlit: true, mirror: Some(PERFECT), ..Default::default() };
    let mirror = r.create_material(&desc).unwrap();
    Rig { r, draws: DrawList::with_capacity(64), scopes: Scopes::default(), cube, mirror, red, green }
}

impl Rig {
    fn block(&mut self, material: MaterialHandle, at: Vec3, size: Vec3) {
        self.draws.push(DrawItem::new(self.cube, material, place(at, size))).unwrap();
    }

    fn shoot(&mut self, camera: &Camera) -> Vec<u8> {
        self.r.draw(SIZE, camera, &env(), &self.draws, &Layers::default(), &mut self.scopes).unwrap();
        assert_eq!(validation_messages(), 0);
        self.r.read_pixels().unwrap()
    }

    fn mirrored(&self) -> u32 {
        self.r.stats().mirror_instances
    }
}

fn env() -> Environment {
    Environment { background: Vec3::new(0.02, 0.02, 0.1), ..Environment::default() }
}

fn place(at: Vec3, size: Vec3) -> Mat4 {
    Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, at)
}

fn look(eye: Vec3, target: Vec3) -> Camera {
    Camera::perspective(eye, target, Vec3::Y, 1.0, 1.0, 0.1, 100.0)
}

fn pixel(p: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * SIZE.0 + x) * 4) as usize;
    [p[i], p[i + 1], p[i + 2]]
}

fn is_green(p: [u8; 3]) -> bool {
    p[1] > 100 && p[0] < 100
}

fn greens(p: &[u8]) -> usize {
    p.as_chunks::<4>().0.iter().filter(|p| is_green([p[0], p[1], p[2]])).count()
}

/// The reference: a perfect mirror looks like a hole with the same things, reflected by hand, behind it.
#[test]
fn a_mirror_shows_the_scene_reflected_at_its_plane() {
    let mut t = rig(&config());
    let body = person();
    let desc = MeshDesc { vertices: &body.vertices, indices: &body.indices, skin: &body.skin, ..MeshDesc::default() };
    let body = t.r.create_mesh_with(&desc).unwrap();
    let mut player = Player::new(0, person_actions().action("walk").unwrap());
    player.seek(0.4);
    let mut palette = Palette::default();
    player.render(1.0, &mut palette);

    let lean = Quat::from_rotation_x(0.5) * Quat::from_rotation_z(0.3);
    // Mirror: middle, turn, size. The eye, and where the things stand. A flat box is the unit cube, scaled.
    let cases = [
        ("floor", Vec3::ZERO, Quat::IDENTITY, Vec3::new(9.0, 0.1, 9.0), Vec3::new(0.0, 2.0, 4.0), Vec3::Y * 1.2),
        (
            "ceiling, eye below",
            Vec3::Y * 3.0,
            Quat::IDENTITY,
            Vec3::new(9.0, 0.1, 9.0),
            Vec3::new(0.0, 1.0, 4.0),
            Vec3::Y,
        ),
        ("wall", Vec3::Z * -2.0, Quat::IDENTITY, Vec3::new(9.0, 9.0, 0.1), Vec3::new(1.0, 1.0, 4.0), Vec3::Y),
        (
            "back of the pane",
            Vec3::Z * 2.0,
            Quat::IDENTITY,
            Vec3::new(9.0, 9.0, 0.1),
            Vec3::new(1.0, 1.0, -4.0),
            Vec3::Y,
        ),
        ("leaning", Vec3::Y * -1.0, lean, Vec3::new(9.0, 0.2, 9.0), Vec3::new(0.0, 2.0, 4.0), Vec3::Y),
        (
            "almost in the plane",
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::new(9.0, 0.1, 9.0),
            Vec3::new(0.0, 0.08, 4.0),
            Vec3::Y,
        ),
    ];
    for (name, middle, turn, size, eye, things) in cases {
        let camera = look(eye, middle);
        let axis = if size.y < 1.0 { Vec3::Y } else { Vec3::Z };
        let side = (eye - middle).dot(turn * axis).signum();
        let n = turn * axis * side;
        let surface = middle + n * size.min_element() / 2.0;
        // p - 2 n (n·p + d)
        let outer = Mat3::from_cols(n * n.x, n * n.y, n * n.z);
        let reflect = Mat4::from_translation(2.0 * n * n.dot(surface)) * Mat4::from_mat3(Mat3::IDENTITY - outer * 2.0);
        let items = |t: &mut Rig, m: Mat4| {
            t.draws
                .push(DrawItem::new(t.cube, t.red, m * place(things + Vec3::X * 0.9, Vec3::new(0.5, 0.8, 0.4))))
                .unwrap();
            t.draws.push(DrawItem::new(t.cube, t.green, m * place(things - Vec3::X * 0.8, Vec3::splat(0.4)))).unwrap();
            let pose = Some(t.draws.push_pose(&palette).unwrap());
            let person = m * Mat4::from_scale_rotation_translation(
                Vec3::splat(0.7),
                Quat::from_rotation_y(0.6),
                things - Vec3::Y * 0.4,
            );
            t.draws.push(DrawItem { pose, ..DrawItem::new(body, t.green, person) }).unwrap();
        };
        t.draws.clear();
        items(&mut t, Mat4::IDENTITY);
        let alone = t.shoot(&camera);
        t.draws
            .push(DrawItem::new(t.cube, t.mirror, Mat4::from_scale_rotation_translation(size, turn, middle)))
            .unwrap();
        let real = t.shoot(&camera);
        assert_eq!(t.mirrored(), 3, "{name}: the mirror does not mirror itself");
        t.draws.clear();
        items(&mut t, Mat4::IDENTITY);
        items(&mut t, reflect);
        let by_hand = t.shoot(&camera);
        assert_eq!(t.mirrored(), 0);
        // Only where the mirror is: around it, the hand-made picture shows more.
        let mirror_only = {
            t.draws.clear();
            t.draws
                .push(DrawItem::new(t.cube, t.green, Mat4::from_scale_rotation_translation(size, turn, middle)))
                .unwrap();
            t.shoot(&camera)
        };
        let (mut shown, mut off, mut seen) = (0, 0, 0);
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                if !is_green(pixel(&mirror_only, x, y)) {
                    continue;
                }
                let (a, b) = (pixel(&real, x, y), pixel(&by_hand, x, y));
                // The narrow side of the box is blue-black: it has no picture of its own.
                shown += 1;
                off += usize::from(a.iter().zip(b).any(|(a, b)| a.abs_diff(b) > 12));
                seen += usize::from(b != pixel(&alone, x, y));
            }
        }
        println!("{name}: {shown} pixels of mirror, {seen} with an image, {off} off");
        assert!(seen > 300, "{name}: the images are in view: {seen}");
        assert!(off * 100 < shown, "{name}: {off} of {shown} differ");
    }
}

#[test]
fn the_largest_plane_wins_and_panes_in_one_plane_share_it() {
    let mut t = rig(&config());
    let camera = look(Vec3::ZERO, Vec3::NEG_Z);
    let flat = |h: f32| Vec3::new(1.0, h, 0.02);
    // Two panes in one plane, together larger than the third one, which is nearer to the eye than theirs.
    let scene = |t: &mut Rig, single: f32| {
        t.draws.clear();
        t.block(t.mirror, Vec3::new(-1.6, 0.0, -4.0), flat(1.0));
        t.block(t.mirror, Vec3::new(-0.5, 0.0, -4.0), flat(1.0));
        t.block(t.mirror, Vec3::new(1.2, 0.0, -3.9), flat(single));
        // Behind the eye: only mirrors show it, as a green wall.
        t.block(t.green, Vec3::new(0.0, 0.0, 3.0), Vec3::new(20.0, 20.0, 0.1));
    };
    let at = |p: &[u8]| [34, 98, 200].map(|x| is_green(pixel(p, x, 128)));
    scene(&mut t, 1.0);
    assert_eq!(at(&t.shoot(&camera)), [true, true, false], "the other one shows the sky");
    // Now it is the larger one, a little: the choice stays, so that it cannot flicker. Much larger: it changes.
    scene(&mut t, 2.3);
    assert_eq!(at(&t.shoot(&camera)), [true, true, false]);
    scene(&mut t, 3.0);
    assert_eq!(at(&t.shoot(&camera)), [false, false, true]);
    // And back the same way.
    scene(&mut t, 1.7);
    assert_eq!(at(&t.shoot(&camera)), [false, false, true]);
    scene(&mut t, 1.0);
    assert_eq!(at(&t.shoot(&camera)), [true, true, false]);
}

#[test]
fn no_pass_without_a_mirror_in_view() {
    let mut t = rig(&config());
    let camera = look(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, -5.0));
    let mut count = |mirror_at: Vec3, change: &dyn Fn(&mut DrawItem)| {
        t.draws.clear();
        t.block(t.green, Vec3::new(0.0, 0.8, -4.0), Vec3::splat(0.5));
        let mut item = DrawItem::new(t.cube, t.mirror, place(mirror_at, Vec3::new(4.0, 0.1, 4.0)));
        change(&mut item);
        t.draws.push(item).unwrap();
        t.shoot(&camera);
        (t.mirrored(), t.r.stats().mirror_draw_calls)
    };
    assert_eq!(count(Vec3::Z * -3.0, &|_| {}), (1, 1), "in view");
    assert_eq!(count(Vec3::Z * 4.0, &|_| {}), (0, 0), "behind the eye");
    assert_eq!(count(Vec3::new(40.0, 0.0, -3.0), &|_| {}), (0, 0), "beside");
    assert_eq!(count(Vec3::Z * -3.0, &|i| i.in_mirrors = InMirrors::Only), (0, 0), "a mirror only for mirrors");
    // The eye inside the slab sees neither side.
    assert_eq!(count(Vec3::new(0.0, 1.0, -3.0), &|_| {}), (0, 0), "in the plane");
    t.r.mirror.max_distance = 0.0;
    t.block(t.mirror, Vec3::Z * -3.0, Vec3::new(4.0, 0.1, 4.0));
    t.shoot(&camera);
    assert_eq!(t.mirrored(), 0, "switched off");
}

#[test]
fn objects_choose_whether_mirrors_show_them() {
    let mut t = rig(&config());
    let camera = look(Vec3::new(0.0, 1.0, 3.0), Vec3::new(0.0, 0.5, -3.0));
    let mut shoot = |in_mirrors, max_distance| {
        t.draws.clear();
        t.block(t.mirror, Vec3::Z * -3.0, Vec3::new(9.0, 0.1, 9.0));
        t.draws
            .push(DrawItem {
                in_mirrors,
                ..DrawItem::new(t.cube, t.green, place(Vec3::new(0.0, 0.8, -2.0), Vec3::splat(0.6)))
            })
            .unwrap();
        t.r.mirror.max_distance = max_distance;
        let p = t.shoot(&camera);
        (greens(&p), t.r.stats().instances, t.mirrored())
    };
    let (both, no, only) = (shoot(InMirrors::Yes, 50.0), shoot(InMirrors::No, 50.0), shoot(InMirrors::Only, 50.0));
    assert!(no.0 > 100 && only.0 > 100, "{no:?} {only:?}");
    assert_eq!(both.0, no.0 + only.0);
    assert_eq!([(both.1, both.2), (no.1, no.2), (only.1, only.2)], [(2, 1), (2, 0), (1, 1)]);
    assert_eq!(shoot(InMirrors::Yes, 2.0), (no.0, 2, 0), "too far away");
}

#[test]
fn mirrors_need_their_target_and_a_solid_edge() {
    let desc = MaterialDesc { mirror: Some(Mirror::default()), ..Default::default() };
    let mut off = Renderer::headless(SIZE, &RenderConfig { mirror_scale: 0.0, ..config() }).unwrap();
    assert_eq!(off.create_material(&desc).unwrap_err().info.code, "E0403");
    let plain = off.create_material(&MaterialDesc::default()).unwrap();
    assert_eq!(off.set_mirror(plain, Some(Mirror::default())).unwrap_err().info.code, "E0403");

    let mut t = rig(&config());
    let cut = MaterialDesc { alpha_cutoff: Some(0.5), ..desc };
    assert_eq!(t.r.create_material(&cut).unwrap_err().info.code, "E0403");
    // A material that a package made becomes a mirror later, and stops being one.
    let camera = look(Vec3::new(0.0, 1.0, 3.0), Vec3::new(0.0, 0.5, -3.0));
    t.block(t.red, Vec3::Z * -3.0, Vec3::new(9.0, 0.1, 9.0));
    t.block(t.green, Vec3::new(0.0, 0.8, -2.0), Vec3::splat(0.6));
    let before = t.shoot(&camera);
    t.r.set_mirror(t.red, Some(PERFECT)).unwrap();
    assert!(greens(&t.shoot(&camera)) > greens(&before) + 100);
    t.r.set_mirror(t.red, None).unwrap();
    assert_eq!(t.shoot(&camera), before);
}

#[test]
fn native_size_follows_the_output() {
    let mut r =
        Renderer::headless((320, 180), &RenderConfig { anti_alias: true, mirror_scale: 0.5, ..config() }).unwrap();
    let (v, i) = scene::build_box_mesh(Vec3::splat(0.5), Vec2::ONE);
    let cube = r.create_mesh(&v, &i).unwrap();
    let mirror = MaterialDesc { unlit: true, mirror: Some(PERFECT), ..Default::default() };
    let mirror = r.create_material(&mirror).unwrap();
    let white = r.create_material(&MaterialDesc { unlit: true, ..Default::default() }).unwrap();
    let mut draws = DrawList::with_capacity(4);
    draws.push(DrawItem::new(cube, white, place(Vec3::Z * -5.0, Vec3::splat(2.0)))).unwrap();
    draws.push(DrawItem::new(cube, mirror, place(Vec3::new(0.0, -1.5, -5.0), Vec3::new(9.0, 0.1, 9.0)))).unwrap();
    let camera = Camera::perspective(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y, 1.0, 16.0 / 9.0, 0.1, 100.0);
    let mut scopes = Scopes::default();
    let mut bytes = Vec::new();
    // Twice: old targets are given back.
    for (w, h) in [(320, 180), (640, 360), (200, 300), (0, 0), (320, 180), (640, 360), (200, 300)] {
        r.draw((w, h), &camera, &env(), &draws, &Layers::default(), &mut scopes).unwrap();
        if w == 0 {
            continue;
        }
        let p = r.read_pixels().unwrap();
        assert_eq!(p.len(), (w * h * 4) as usize);
        assert_eq!(r.internal_size(), (w, h));
        assert_eq!(r.stats().mirror_instances, 1);
        // Square, whatever the shape of the output: the camera takes its aspect.
        let lit = |x: u32, y: u32| p[((y * w + x) * 4) as usize] > 200;
        let wide = (0..w).filter(|&x| lit(x, h / 2)).count() as i32;
        let high = (0..h).filter(|&y| lit(w / 2, y) && y < h * 3 / 4).count() as i32;
        assert!(wide > 40 && (wide - high).abs() <= 3, "{w}x{h}: {wide} x {high}");
        bytes.push(r.gpu_memory().used_bytes);
    }
    assert_eq!(bytes[..3], bytes[3..], "memory after the second round");
    assert_eq!(validation_messages(), 0);
}

#[test]
fn a_fixed_size_stays_and_smooth_edges_are_a_choice() {
    let picture = |anti_alias, output| {
        let config =
            RenderConfig { native: false, internal_size: (256, 144), anti_alias, mirror_scale: 0.0, ..config() };
        let mut t = rig_plain(&config, output);
        let item = Mat4::from_rotation_translation(Quat::from_rotation_z(0.3), Vec3::Z * -3.0);
        t.1.push(DrawItem::new(t.2, t.3, item)).unwrap();
        let camera = Camera::perspective(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y, 1.0, 16.0 / 9.0, 0.1, 100.0);
        t.0.draw(output, &camera, &env(), &t.1, &Layers::default(), &mut Scopes::default()).unwrap();
        assert_eq!(t.0.internal_size(), (256, 144));
        t.0.read_pixels().unwrap()
    };
    let shades = |p: &[u8]| {
        let mut seen: Vec<u8> = p.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
        seen.sort_unstable();
        seen.dedup();
        seen.len()
    };
    let (hard, smooth) = (picture(false, (256, 144)), picture(true, (256, 144)));
    assert_eq!(shades(&hard), 2);
    assert!(shades(&smooth) > 10, "{} shades at the edge", shades(&smooth));
    assert_eq!(shades(&picture(false, (512, 288))), 2);
    assert_eq!(validation_messages(), 0);
}

fn rig_plain(config: &RenderConfig, output: (u32, u32)) -> (Renderer, DrawList, MeshHandle, MaterialHandle) {
    let mut r = Renderer::headless(output, config).unwrap();
    r.post.dither = 0.0;
    let (v, i) = scene::build_box_mesh(Vec3::splat(0.5), Vec2::ONE);
    let cube = r.create_mesh(&v, &i).unwrap();
    let white = r.create_material(&MaterialDesc { unlit: true, ..Default::default() }).unwrap();
    (r, DrawList::with_capacity(4), cube, white)
}

#[test]
fn a_mirror_that_comes_and_goes_allocates_nothing() {
    let mut t = rig(&config());
    let camera = look(Vec3::new(0.0, 1.0, 3.0), Vec3::new(0.0, 0.5, -3.0));
    for i in 0..30 {
        t.draws.clear();
        t.block(t.green, Vec3::new(0.0, 0.8, -2.0), Vec3::splat(0.6));
        if i % 3 != 0 {
            t.block(t.mirror, Vec3::Z * -3.0, Vec3::new(9.0, 0.1, 9.0));
        }
        section_begin();
        t.r.draw(SIZE, &camera, &env(), &t.draws, &Layers::default(), &mut t.scopes).unwrap();
        let made = section_end();
        assert!(i < 6 || made == 0, "frame {i}: {made} allocations");
        assert_eq!(t.mirrored(), u32::from(i % 3 != 0));
    }
    assert_eq!(t.r.late_pipelines(), 0);
}
