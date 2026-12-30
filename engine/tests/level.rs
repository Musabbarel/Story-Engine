//! Loading packages in the background. Needs a Vulkan 1.3 GPU with BC textures.

use std::path::{Path, PathBuf};

use glam::{Mat4, Quat, Vec2, Vec3};
use story_engine::anim::{Palette, Player};
use story_engine::core::error::EngineError;
use story_engine::core::measure::{CountingAlloc, Scopes, section_begin, section_end};
use story_engine::package::*;
use story_engine::render::models::{person, person_skeleton};
use story_engine::render::*;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const SIZE: (u32, u32) = (256, 256);

/// Solid 5:6:5 color as BC1, 8x8 with all mips.
fn solid(c: u16) -> Vec<u8> {
    let [lo, hi] = c.to_le_bytes();
    [lo, hi, 0, 0, 0, 0, 0, 0].repeat(4 + 1 + 1 + 1)
}

fn bytes<T: Copy>(v: &[T], each: impl Fn(&T) -> Vec<u8>) -> Vec<u8> {
    v.iter().flat_map(each).collect()
}

fn add_mesh(p: &mut Package, v: &[Vertex], i: &[u32], skin: &[SkinVertex], material: u32) -> u32 {
    let points = || v.iter().map(|v| Vec3::from_array(v.pos));
    p.meshes.push(MeshRec {
        name: 0,
        first_vertex: (p.vertices.len() / 24) as u32,
        vertex_count: v.len() as u32,
        first_index: (p.indices.len() / 4) as u32,
        index_count: i.len() as u32,
        material,
        skin: if skin.is_empty() { NONE } else { 0 },
        first_skin: if skin.is_empty() { NONE } else { (p.skin_vertices.len() / 8) as u32 },
        min: points().fold(Vec3::INFINITY, Vec3::min).to_array(),
        max: points().fold(Vec3::NEG_INFINITY, Vec3::max).to_array(),
    });
    p.vertices.extend(bytes(v, |v| {
        let mut out: Vec<u8> = v.pos.iter().flat_map(|f| f.to_le_bytes()).collect();
        out.extend(v.normal.map(|n| n as u8));
        out.extend(v.uv.iter().chain(&v.uv2).flat_map(|u| u.to_le_bytes()));
        out
    }));
    p.indices.extend(bytes(i, |i| i.to_le_bytes().to_vec()));
    p.skin_vertices.extend(bytes(skin, |s| [s.joints, s.weights].concat()));
    p.meshes.len() as u32 - 1
}

/// Where the armature stands.
const ROOT: Vec3 = Vec3::new(0.7, 0.0, 0.2);

/// A person whose joints are listed backwards, below an armature node; and three boxes.
fn sample() -> Package {
    let mut p = Package { names: vec!["thing".into(), "zone".into(), "raise".into()], ..Package::default() };
    let node = |name, parent, t: Vec3| NodeRec { name, parent, t: t.into(), r: [0., 0., 0., 1.], s: [1.; 3] };
    p.nodes.push(node(0, NONE, ROOT));
    let bones = person_skeleton().bones();
    for b in bones {
        p.names.push(b.name.clone());
        let parent = b.parent.map_or(0, |p| p as u32 + 1);
        p.nodes.push(node(p.names.len() as u32 - 1, parent, b.rest.translation));
    }
    let hand = person_skeleton().bone("hand_r").unwrap() as u32 + 1;
    p.names.push("socket_grip".into());
    p.nodes.push(node(p.names.len() as u32 - 1, hand, Vec3::new(0.0, -0.1, 0.0)));
    let last = bones.len() as u8 - 1;
    for (i, b) in bones.iter().enumerate().rev() {
        p.joints.push(JointRec { skin: 0, node: i as u32 + 1, inverse_bind: b.inverse_bind.to_cols_array() });
    }
    let arm = person_skeleton().bone("upper_arm_r").unwrap() as u32 + 1;
    let raised = Quat::from_rotation_z(1.4).to_array();
    p.anim.extend([0.0, 1.0]);
    p.anim.extend([0.0, 0.0, 0.0, 1.0].into_iter().chain(raised));
    let channel = ChannelRec { clip_name: 2, node: arm, path: 1, count: 2, first_value: 2, ..ChannelRec::default() };
    p.channels.push(ChannelRec { step: 1, ..channel });

    for (i, c) in [0xF800, 0x07E0, 0x001F].into_iter().enumerate() {
        let data = solid(c);
        let (offset, len) = ((i * data.len()) as u32, data.len() as u32);
        p.textures.push(TextureRec { name: 0, format: 1, width: 8, height: 8, mips: 4, offset, len, srgb: 1 });
        p.texture_data.extend(data);
        let plain = MaterialRec { normal: NONE, emissive_map: NONE, roughness: 1.0, ..MaterialRec::default() };
        p.materials.push(MaterialRec { base: i as u32, base_color: [1.0; 4], ..plain });
    }
    let man = person();
    let skin: Vec<SkinVertex> =
        (man.skin.iter()).map(|s| SkinVertex { joints: s.joints.map(|j| last - j), weights: s.weights }).collect();
    let (v, i) = scene::build_box_mesh(Vec3::splat(0.3), Vec2::ONE);
    let boxes: Vec<u32> = [1, 2, NONE].map(|m| add_mesh(&mut p, &v, &i, &[], m)).to_vec();
    let body = add_mesh(&mut p, &man.vertices, &man.indices, &skin, 0);
    for (k, mesh) in boxes.into_iter().chain([body]).enumerate() {
        let at = Mat4::from_translation(Vec3::new(-1.0, k as f32 * 0.8 + 0.3, 0.0));
        let transform = if mesh == body { Mat4::IDENTITY } else { at }.to_cols_array();
        p.instances.push(InstanceRec { node: 0, mesh, zone: 1, flags: 0, transform });
    }
    p
}

struct Rig {
    r: Renderer,
    draws: DrawList,
    dir: PathBuf,
}

impl Rig {
    fn new(name: &str, config: RenderConfig) -> Self {
        let dir = std::env::temp_dir().join(format!("story-engine-level-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = RenderConfig { pipeline_cache: None, internal_size: SIZE, ..config };
        let mut r = Renderer::headless(SIZE, &config).unwrap();
        r.post.dither = 0.0;
        Self { r, draws: DrawList::with_capacity(16), dir }
    }

    fn save(&self, name: &str, p: &Package) -> PathBuf {
        let path = self.dir.join(name);
        p.save(&path).unwrap();
        path
    }

    /// Draws the list and returns the heap allocations of the frame.
    fn frame(&mut self) -> u64 {
        let camera = Camera::perspective(Vec3::new(0.0, 1.2, -3.4), Vec3::Y, Vec3::Y, 0.9, 1.0, 0.1, 50.0);
        section_begin();
        self.r
            .draw(SIZE, &camera, &Environment::default(), &self.draws, &Layers::default(), &mut Scopes::default())
            .unwrap();
        let allocs = section_end();
        assert_eq!(validation_messages(), 0);
        allocs
    }

    /// Frames until the next result arrives, and the most allocations in one of them.
    fn wait(&mut self) -> (Result<Level, EngineError>, u64) {
        let mut most = 0;
        for _ in 0..20_000 {
            most = most.max(self.frame());
            if let Some(level) = self.r.take_level() {
                return (level, most);
            }
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        panic!("no level after 20000 frames");
    }

    fn load(&mut self, path: &Path) -> Result<Level, EngineError> {
        self.r.load_level(path).unwrap();
        self.wait().0
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_package_loads_while_frames_run_and_looks_like_meshes_made_by_hand() {
    // The smallest limit, so that the 200 KB of the level need several frames.
    let mut t = Rig::new("load", RenderConfig { upload_bytes_per_frame: 1, ..RenderConfig::default() });
    // Something in front of it in the shared buffers.
    let (v, i) = scene::build_box_mesh(Vec3::splat(0.3), Vec2::ONE);
    let cube = t.r.create_mesh(&v, &i).unwrap();
    let path = t.save("a.pak", &sample());
    t.frame();
    t.r.load_level(&path).unwrap();
    let (level, allocs) = t.wait();
    let level = level.unwrap();
    assert_eq!(allocs, 0, "loading must not allocate in a frame");
    assert_eq!((level.meshes.len(), level.materials.len(), level.items.len()), (4, 4, 4));
    assert!(level.package.vertices.is_empty() && level.package.texture_data.is_empty());
    assert_eq!(level.package.clip_names().collect::<Vec<_>>(), ["raise"]);

    // Pose the person with the clip of the package: held until the last moment, then the arm is up.
    let skin = &level.skins[0];
    assert_eq!(skin.skeleton.bones()[0].name, "hips");
    assert!((skin.root.w_axis.truncate() - ROOT).length() < 1e-6);
    let grip = skin.skeleton.socket("grip").unwrap();
    assert_eq!((skin.skeleton.bones()[grip.bone].name.as_str(), grip.offset.w_axis.y), ("hand_r", -0.1));
    let clip = level.package.clip(0, skin).unwrap();
    let text = r#"(actions: [(name: "raise", clip: "raise")])"#;
    let character = story_engine::anim::Character::parse("t", text, &[("raise", &clip)], &[]).unwrap();
    let mut player = Player::new(0, character.action("raise").unwrap());
    let (mut palette, mut pictures) = (Palette::default(), Vec::new());
    for seconds in [0.5, 1.0] {
        player.seek(seconds);
        player.render(1.0, &mut palette);
        t.draws.clear();
        let pose = Some(t.draws.push_pose(&palette).unwrap());
        for (n, item) in level.items.iter().enumerate() {
            t.draws.push(DrawItem { pose: pose.filter(|_| n == 3), ..*item }).unwrap();
        }
        t.r.lod_pixels = 0.0;
        t.frame();
        assert_eq!((t.r.stats().instances, t.r.stats().rejected), (4, 0));
        pictures.push(t.r.read_pixels().unwrap());
    }
    let differing = |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > 3).count();
    assert!(differing(&pictures[0], &pictures[1]) > 500, "the arm moved");

    // The same by hand, for the first picture: rest pose.
    let man = person();
    let hand = t.r.create_mesh(&man.vertices, &man.indices).unwrap();
    let mut color = |c: [f32; 3]| t.r.create_material(&MaterialDesc { base_color: c, ..Default::default() }).unwrap();
    let [red, green, blue, white] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [1.; 3]].map(&mut color);
    t.draws.clear();
    for (k, m) in [green, blue, white].into_iter().enumerate() {
        let at = Mat4::from_translation(Vec3::new(-1.0, k as f32 * 0.8 + 0.3, 0.0));
        t.draws.push(DrawItem::new(cube, m, at)).unwrap();
    }
    t.draws.push(DrawItem::new(hand, red, Mat4::from_translation(ROOT))).unwrap();
    t.frame();
    let by_hand = t.r.read_pixels().unwrap();
    assert!(differing(&pictures[0], &by_hand) < 60, "{}", differing(&pictures[0], &by_hand));
}

#[test]
fn levels_come_and_go_without_leaking_or_waiting() {
    let mut t = Rig::new("cycle", RenderConfig::default());
    let path = t.save("a.pak", &sample());
    let mut used = Vec::new();
    for _ in 0..12 {
        let level = t.load(&path).unwrap();
        t.draws.clear();
        level.items[..3].iter().for_each(|&i| t.draws.push(i).unwrap());
        t.frame();
        assert_eq!(t.r.stats().instances, 3);
        used.push(t.r.gpu_memory().used_bytes);
        t.r.unload_level(level);
        // The old list is still drawn once: fine. Later the handles are stale.
        t.frame();
        assert_eq!(t.r.stats().rejected, 0);
        (0..4).for_each(|_| assert_eq!(t.frame(), 0));
        assert_eq!(t.r.stats().rejected, 3);
    }
    assert!(used.iter().all(|&u| u == used[0]), "{used:?}");
}

#[test]
fn bad_files_and_full_pools_are_reported_and_the_next_level_still_loads() {
    let mut t = Rig::new("bad", RenderConfig { max_texture_arrays: 1, max_materials: 6, ..RenderConfig::default() });
    let good = t.save("good.pak", &sample());
    let code = |r: Result<Level, EngineError>| r.err().expect("must fail").info.code;
    assert_eq!(code(t.load(Path::new("/nowhere/x.pak"))), "E0700");
    let mut file = std::fs::read(&good).unwrap();
    let middle = file.len() / 2;
    file[middle] ^= 1;
    std::fs::write(t.dir.join("broken.pak"), file).unwrap();
    let broken = t.dir.join("broken.pak");
    assert_eq!(code(t.load(&broken)), "E0711");

    // A plain node between two joints.
    let mut p = sample();
    let gap = p.joints.iter().position(|j| j.node == 3).unwrap();
    p.joints.remove(gap);
    p.skin_vertices.as_chunks_mut::<8>().0.iter_mut().for_each(|v| v[..4].iter_mut().for_each(|j| *j = 0));
    let gap = t.save("gap.pak", &p);
    assert_eq!(code(t.load(&gap)), "E0430");
    // Two sizes of textures need two arrays.
    let mut p = sample();
    (p.textures[2].mips, p.textures[2].len) = (1, 32);
    p.texture_data.truncate(p.textures[2].offset as usize + 32);
    let arrays = t.save("arrays.pak", &p);
    assert_eq!(code(t.load(&arrays)), "E0404");

    let level = t.load(&good).unwrap();
    assert_eq!(code(t.load(&good)), "E0404", "no room for four more materials");
    t.r.unload_level(level);
    (0..4).for_each(|_| assert_eq!(t.frame(), 0));
    let level = t.load(&good).unwrap();
    assert_eq!(level.items.len(), 4);

    // The thread takes one file at a time; the queue holds 8 more.
    let results: Vec<_> = (0..60).map(|_| t.r.load_level("/nowhere/x.pak")).collect();
    let refused = results.into_iter().filter_map(Result::err).next().expect("a full queue");
    assert_eq!(refused.info.code, "E0404");
}

/// `sample` with two lit zones: "zone" (8 texels wide, switches "lamp" and "sign") holds the first box, "yard"
/// (32 texels) the second. The third box breaks and the person moves.
fn lit_sample() -> Package {
    let mut p = sample();
    let first = p.names.len() as u32;
    p.names.extend(["lamp", "sign", "yard"].map(String::from));
    let zones = [(1, 8u32, [first, first + 1], -1.0), (first + 2, 32, [first + 1, NONE], 20.0)];
    // Light of the layers of each zone.
    let light = [[Vec3::X * 0.5, Vec3::Y * 0.5, Vec3::Z * 0.5], [Vec3::splat(0.1), Vec3::splat(0.6), Vec3::ZERO]];
    for ((zone, side, switches, x), light) in zones.into_iter().zip(light) {
        let offset = p.light_data.len() as u32;
        let (origin, counts) = ([x, 0.0, 0.0], [2, 1, 1]);
        p.lighting.push(ZoneRec { zone, switches, side, origin, spacing: 1.0, counts, offset, key: [0; 2] });
        let layers = if switches[1] == NONE { 2 } else { 3 };
        let mut fill = |count: usize, value: u32| p.light_data.extend(std::iter::repeat_n(value, count));
        fill(lighting::SKY, rgb9e5(Vec3::new(0.0, 0.3, 0.6)));
        fill(6 * lighting::CUBE * lighting::CUBE, rgb9e5(Vec3::splat(0.2)));
        let texels = (side * side) as usize;
        light[..layers].iter().for_each(|&c| fill(texels, rgb9e5(c)));
        fill(texels * layers, light_direction(Vec3::Y, 0.5));
        light[..layers].iter().for_each(|&c| fill(2 * 6, rgb9e5(c)));
    }
    p.instances[1].zone = first + 2;
    p.instances.iter_mut().for_each(|i| i.flags = 1);
    // Its own node, so that only this box is loose.
    p.nodes.push(NodeRec { parent: NONE, r: [0., 0., 0., 1.], s: [1.; 3], ..NodeRec::default() });
    p.instances[2].node = p.nodes.len() as u32 - 1;
    let last = p.instances[2].node;
    p.channels.push(ChannelRec { clip_name: 2, node: last, path: 0, count: 0, ..ChannelRec::default() });
    p
}

#[test]
fn baked_light_loads_with_the_level_and_switches_dim_their_zone() {
    let mut t = Rig::new("light", RenderConfig { max_lightmaps: 2, ..RenderConfig::default() });
    let path = t.save("lit.pak", &lit_sample());
    let used = t.r.gpu_memory().used_bytes;
    for _ in 0..6 {
        t.r.load_level(&path).unwrap();
        let (level, allocs) = t.wait();
        let mut level = level.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(allocs, 0);
        assert!(level.package.light_data.is_empty());
        let lit = |i: usize| matches!(level.items[i].baked, Baked::Lightmap { page, .. } if page == i as u32);
        assert!(lit(0) && lit(1) && level.items[2].baked == Baked::None && level.items[3].baked == Baked::None);

        let light = level.light.as_mut().unwrap();
        assert_eq!(light.switches().collect::<Vec<_>>(), ["lamp", "sign", "sign"]);
        let camera =
            Camera::perspective(Vec3::new(-1.0, 0.7, 2.5), Vec3::new(-1.0, 0.7, 0.0), Vec3::Y, 0.9, 1.0, 0.1, 50.0);
        let white = t.r.create_material(&MaterialDesc::default()).unwrap();
        let items = [0, 1].map(|i| DrawItem { material: white, ..level.items[i] });
        let mut shoot = |light: &LevelLight| {
            t.draws.clear();
            items.iter().for_each(|&i| t.draws.push(i).unwrap());
            let mut env = Environment { sun: None, ..Environment::default() };
            light.apply(&mut env, Vec3::new(-1.0, 0.0, 0.0));
            t.r.draw(SIZE, &camera, &env, &t.draws, &Layers::default(), &mut Scopes::default()).unwrap();
            assert_eq!(validation_messages(), 0);
            let p = t.r.read_pixels().unwrap();
            // Lower box, upper box, sky.
            [172, 88, 4].map(|y| {
                let i = (y * SIZE.0 as usize + 128) * 4;
                [p[i], p[i + 1], p[i + 2]].map(i32::from)
            })
        };
        let [low, high, sky] = shoot(light);
        assert!(low[0] > 120 && low[1] > 120 && low[2] > 120, "all layers of the first zone: {low:?}");
        assert!(sky[2] > sky[1] + 20 && sky[0] < 10, "{sky:?}");
        assert!(light.set_switch("lamp", 0.0) && !light.set_switch("nothing", 1.0));
        let [off, same, _] = shoot(light);
        assert!(off[0] == low[0] && off[1] < 10 && off[2] == low[2] && same == high, "{off:?} {same:?}");
        // One name in both zones.
        assert!(light.set_switch("sign", 0.0));
        let [off, dark, _] = shoot(light);
        assert!(off[2] < 10 && dark[0] < high[0] - 60 && dark[0] > 40, "{off:?} {dark:?}");

        // Probes follow the switches, and the nearest zone answers.
        let color = |light: &LevelLight, x| {
            let Baked::Probe(p) = light.sample(Vec3::new(x, 0.0, 0.0)) else { panic!("a probe") };
            p[2]
        };
        assert_eq!(color(light, -0.5), rgb9e5(Vec3::X * 0.5));
        assert_eq!(color(light, 20.5), rgb9e5(Vec3::splat(0.1)));
        light.set_switch("sign", 1.0);
        assert_eq!(color(light, 20.5), rgb9e5(Vec3::splat(0.7)));

        // Given back while the last frames still use it, and a stale environment stays harmless.
        let mut env = Environment::default();
        light.apply(&mut env, Vec3::ZERO);
        t.r.unload_level(level);
        t.draws.clear();
        t.r.destroy_material(white).unwrap();
        for _ in 0..5 {
            t.r.draw(SIZE, &camera, &env, &t.draws, &Layers::default(), &mut Scopes::default()).unwrap();
            assert_eq!(validation_messages(), 0);
        }
        assert_eq!(t.r.gpu_memory().used_bytes, used);
    }
}

/// Pixels of the draw list seen by a camera on the first two boxes of `lit_sample`, all in one white material.
fn lit_picture(t: &mut Rig, light: &LevelLight) -> Vec<u8> {
    let camera =
        Camera::perspective(Vec3::new(-1.0, 0.7, 2.5), Vec3::new(-1.0, 0.7, 0.0), Vec3::Y, 0.9, 1.0, 0.1, 50.0);
    let mut env = Environment { sun: None, ..Environment::default() };
    light.apply(&mut env, Vec3::new(-1.0, 0.0, 0.0));
    t.r.draw(SIZE, &camera, &env, &t.draws, &Layers::default(), &mut Scopes::default()).unwrap();
    t.r.read_pixels().unwrap()
}

#[test]
fn the_first_person_view_keeps_the_baked_light_of_every_zone() {
    let mut t = Rig::new("view", RenderConfig { max_lightmaps: 2, ..RenderConfig::default() });
    let mut package = lit_sample();
    // The second box as the packer writes merged static geometry.
    package.instances[1].flags = 3;
    let path = t.save("lit.pak", &package);
    t.r.load_level(&path).unwrap();
    let mut level = t.wait().0.unwrap_or_else(|e| panic!("{e}"));
    let white = t.r.create_material(&MaterialDesc::default()).unwrap();
    level.items.iter_mut().for_each(|i| i.material = white);
    level.items.iter().take(2).for_each(|&i| t.draws.push(DrawItem { casts_shadow: true, ..i }).unwrap());
    let right = lit_picture(&mut t, level.light.as_ref().unwrap());

    // The third box and the person move: their node is the game's.
    let moving: Vec<u32> = package.instances[2..].iter().map(|i| i.node).collect();
    let mut package_nodes = level.package.instances.iter_mut().enumerate();
    package_nodes.by_ref().skip(2).for_each(|(_, i)| i.node = moving[0]);
    let view = story_engine::fps::LevelView::new(level, |node| node == moving[0]);
    t.draws.clear();
    view.fixed(&mut t.draws).unwrap();
    assert_eq!(t.draws.len(), 2);
    assert!(lit_picture(&mut t, view.level.light.as_ref().unwrap()) == right, "the boxes are lit differently");
}
