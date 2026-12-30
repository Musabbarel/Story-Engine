//! Last light at the lake. Original CC0 meshes, textures and poses.
#[path = "../../tests/common/mod.rs"]
mod common;
mod people;
mod shore;
use common::Glb;
use glam::{Mat4, Quat, Vec3 as V, vec3 as v};
use serde_json::json;
use std::{f32::consts::TAU, fs, path::Path};
use story_engine::{
    anim::{Character, Palette, Player},
    render::*,
};
const DIR: &str = "sample/winter_lake";
const SIZE: (u32, u32) = (1600, 900);
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Default)]
struct Shape {
    p: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    idx: Vec<u32>,
    joint: Vec<u8>,
    bone: u8,
}
impl Shape {
    fn point(&mut self, p: V, u: f32, t: f32) {
        self.p.push(p.to_array());
        self.uv.push([u, t]);
        self.joint.extend([self.bone, 0, 0, 0]);
    }
    fn grid(&mut self, n: u32, h: u32, f: impl Fn(f32, f32) -> (V, f32, f32)) {
        let start = self.p.len() as u32;
        for j in 0..=h {
            for i in 0..=n {
                let (p, u, t) = f(i as f32 / n as f32, j as f32 / h as f32);
                self.point(p, u, t);
                let a = start + j * (n + 1) + i;
                if i < n && j < h {
                    self.idx.extend([a, a + 1, a + n + 1, a + 1, a + n + 2, a + n + 1]);
                }
            }
        }
    }
    // A surface of revolution around local Y. Atlas rows hold different fabrics.
    fn lathe(&mut self, at: V, q: Quat, r: V, row: u32, n: u32, profile: &[(f32, f32)]) {
        self.grid(n, profile.len() as u32 - 1, |u, t| {
            let (y, w) = profile[(t * (profile.len() - 1) as f32).round() as usize];
            let (s, c) = (TAU * u).sin_cos();
            (at + q * (r * v(s * w, y, c * w)), u, (row as f32 + 0.03 + t * 0.94) / 16.)
        });
    }
    fn oval(&mut self, p: V, r: V, row: u32, n: u32) {
        self.lathe(
            p,
            Quat::IDENTITY,
            r,
            row,
            n,
            &[(-1., 0.03), (-0.8, 0.61), (-0.38, 0.93), (0.2, 1.), (0.73, 0.67), (1., 0.03)],
        );
    }
    fn tube(&mut self, a: V, b: V, r: f32, row: u32, n: u32) {
        self.lathe(
            a,
            Quat::from_rotation_arc(V::Y, (b - a).normalize()),
            v(r, a.distance(b), r),
            row,
            n,
            &[(0., 0.01), (0.04, 0.86), (0.25, 1.), (0.9, 0.92), (1., 0.73), (1., 0.01)],
        );
    }
    fn mesh(self, g: &mut Glb, name: &str, m: usize) -> usize {
        let p = g.prim(&self.p, &self.uv, &self.idx, Some(m));
        g.mesh(name, vec![p])
    }
}
fn noise(x: u32, y: u32) -> f32 {
    let a = x.wrapping_mul(374761393).wrapping_add(y.wrapping_mul(668265263));
    let b = (a ^ (a >> 13)).wrapping_mul(1274126177);
    ((b ^ (b >> 16)) & 65535) as f32 / 65535.
}
fn tint(rgb: [u8; 3], shade: f32) -> [u8; 4] {
    let [r, g, b] = rgb.map(|x| (x as f32 * shade) as u8);
    [r, g, b, 255]
}
fn texture(g: &mut Glb, name: &str, n: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> usize {
    let mut data = Vec::with_capacity((4 * n * n) as usize);
    for y in 0..n {
        for x in 0..n {
            data.extend(f(x, y));
        }
    }
    let t = g.png(name, n, n, &data);
    g.material(name, Some(t))
}

fn main() -> Result<()> {
    fs::create_dir_all("target/shots")?;
    let mut models = vec![("lake", shore::lake(), V::ZERO, 0.)];
    for (i, (name, pos, angle)) in [
        ("fallen", v(0.26, 0., 0.48), -0.72),
        ("kneeling", v(1.68, 0., -0.04), -1.35),
        ("seated", v(-1.58, 0., -0.48), 0.35),
    ]
    .into_iter()
    .enumerate()
    {
        models.push((name, people::actor(i), pos, angle + TAU * 0.5));
    }
    let mut r =
        Renderer::headless(SIZE, &RenderConfig { internal_size: SIZE, shadow_size: 2048, ..Default::default() })?;
    let mut draws = DrawList::with_capacity(1024);
    let camera = Camera::perspective(v(0., 1.25, 4.55), v(0., 0.74, 0.), V::Y, 0.64, r.aspect(), 0.04, 150.);
    let env = Environment {
        sky: Some(Sky {
            zenith: v(0.09, 0.17, 0.46),
            horizon: v(0.68, 0.51, 0.61),
            stars: 0.2,
            texture: None,
            moon: Some(Moon { direction: v(-0.23, 0.12, -1.), color: v(2., 1.55, 0.91), radius: 0.034 }),
        }),
        fog: Some(Fog { density: 0.009, falloff: 0.06, height: 0. }),
        ambient_sky: v(0.38, 0.5, 0.82),
        ambient_ground: v(0.14, 0.21, 0.37),
        sun: Some(Sun { direction: v(-0.74, 0.38, 0.58), color: v(1.14, 0.73, 0.44) }),
        shadow: Some(Shadow::Sun { radius: 11., strength: 0.87 }),
        ..Default::default()
    };
    let mut levels = vec![];
    for (name, bytes, pos, angle) in models {
        let input = format!("{DIR}/{name}.glb");
        fs::write(&input, bytes)?;
        let out = format!("target/{name}.pak");
        let report = story_engine_pack::pack(input.as_ref(), out.as_ref(), None);
        assert!(report.ok(), "{report}");
        println!("{name} {} triangles, {} bytes", report.stats.triangles, report.stats.package_bytes);
        if name == "lake" {
            let package = story_engine_pack::Package::load(Path::new(&out))?;
            let foliage = package.materials.iter().position(|mat| package.name(mat.name) == "snowy bough").unwrap();
            let mut variants = 0;
            for mesh in package.meshes.iter().filter(|m| m.material as usize == foliage) {
                variants += 1;
                let low = coarse_indices(&package.mesh_vertices(mesh), &package.mesh_indices(mesh));
                assert!(!low.is_empty());
                println!("spruce foliage: {} coarse triangles", low.len() / 3);
            }
            assert_eq!(variants, 3);
        }
        r.load_level(Path::new(&out))?;
        loop {
            r.draw(SIZE, &camera, &env, &draws, &Layers::default(), &mut Default::default())?;
            if let Some(level) = r.take_level() {
                levels.push((level?, Mat4::from_rotation_translation(Quat::from_rotation_y(angle), pos)));
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    for (level, place) in &levels {
        let pose = if let Some(skin) = level.skins.first() {
            let clip = level.package.clip(0, skin)?;
            let actor =
                Character::parse("skater", r#"(actions:[(name:"idle",clip:"idle")])"#, &[("idle", &clip)], &[])?;
            let mut player = Player::new(0, actor.action("idle").unwrap());
            player.seek(0.72);
            let mut palette = Palette::default();
            player.render(1., &mut palette);
            Some(draws.push_pose(&palette)?)
        } else {
            None
        };
        for item in &level.items {
            draws.push(DrawItem { pose, transform: *place * item.transform, casts_shadow: true, ..*item })?;
        }
    }
    for (x, z, radius) in [
        (-2.43, -0.55, 0.46),
        (-0.91, -0.55, 0.46),
        (-1.58, -0.3, 0.75),
        (0.26, 0.48, 0.76),
        (-0.27, 1.04, 0.43),
        (1.56, 0., 0.7),
    ] {
        draws.push_blob(BlobShadow { position: v(x, 0.003, z), normal: V::Y, radius, strength: 0.68 })?;
    }
    r.draw(SIZE, &camera, &env, &draws, &Layers::default(), &mut Default::default())?;
    let s = r.stats();
    println!("{s:?}");
    assert!(s.triangles <= 100000 && s.rejected == 0);
    r.save_png(Path::new("target/shots/winter-lake.png"))?;
    Ok(())
}
