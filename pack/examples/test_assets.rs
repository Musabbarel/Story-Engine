//! Run from workspace root: cargo run -p story-engine-pack --example test_assets
#[path = "../tests/common/mod.rs"]
mod common;
pub(crate) use common::Glb;
use glam::{Mat4, Quat, Vec3, vec3};
use serde_json::{Value, json};
use std::fs;
type P = [f32; 3];
pub(crate) const WOOD: usize = 0;
pub(crate) const STONE: usize = 1;
pub(crate) const BRICK: usize = 2;
const CEMENT: usize = 3;
pub(crate) const GRASS: usize = 4;
pub(crate) const STEEL: usize = 5;
const RED: usize = 6;
pub(crate) const GOLD: usize = 7;
pub(crate) const WHITE: usize = 8;
pub(crate) const GLASS: usize = 9;

pub(crate) fn palette(actor: bool) -> Glb {
    let mut g = Glb::default();
    for (name, base) in [
        ("wood", [181, 115, 65]),
        ("stone", [151, 145, 128]),
        ("brick", [174, 80, 52]),
        ("concrete", [164, 162, 148]),
        ("grass", [107, 142, 56]),
        ("metal", [58, 72, 80]),
        ("skin", [208, 141, 98]),
        ("cloth", [46, 95, 111]),
    ] {
        if actor != matches!(name, "skin" | "cloth") {
            continue;
        }
        let mut pixels = vec![];
        for y in 0..128 {
            for x in 0..128 {
                let hash = |x: i32, y: i32| (x * 713 + y * 191 + x * y * 29) % 23 - 11;
                let u = (x + y / 16 % 2 * 16) % 128;
                let mut c = base;
                let shade = match name {
                    "wood" => {
                        if x % 32 < 2 {
                            -49
                        } else {
                            hash(x, y / 32) + hash(x / 32, 1) + hash(x, y) / 3
                        }
                    }
                    "stone" | "brick" => {
                        if u % 32 < 2 || y % 16 < 2 {
                            c = if name == "stone" { [63, 62, 57] } else { [197, 177, 146] };
                            0
                        } else {
                            hash(u / 32, y / 16) * 2 + hash(x, y)
                        }
                    }
                    "grass" => hash(x / 2, y / 6) * 2 + hash(x, y),
                    "concrete" => {
                        if x == 0 || y == 0 {
                            -39
                        } else {
                            hash(x / 8, y / 8) / 2 + hash(x, y)
                        }
                    }
                    "metal" => hash(1, y) / 2,
                    "cloth" => (x + y) % 2 * 6 - 3,
                    _ => hash(x, y) / 3,
                };
                if name == "cloth" && x >= 96 {
                    c = if y < 64 { [31, 40, 48] } else { [250, 176, 54] };
                }
                pixels.extend(c.map(|v| (v + shade).clamp(0, 255) as u8));
                pixels.push(255);
            }
        }
        let t = g.png(name, 128, 128, &pixels);
        g.material(name, Some(t));
    }
    for (name, rgb) in [
        ("signal", [0.83, 0.075, 0.028]),
        ("ochre", [1., 0.56, 0.065]),
        ("ivory", [0.9, 0.85, 0.67]),
        ("pane", [0.3, 0.72, 0.83]),
        ("ink", [0.025, 0.036, 0.048]),
    ] {
        let id = g.material(name, None);
        g.materials[id]["pbrMetallicRoughness"]["baseColorFactor"] = json!([rgb[0], rgb[1], rgb[2], 1]);
        if name == "pane" {
            g.materials[id]["alphaMode"] = json!("BLEND");
            g.materials[id]["pbrMetallicRoughness"] =
                json!({"baseColorFactor": [0.45, 0.78, 0.85, 0.22], "metallicFactor": 0.0, "roughnessFactor": 0.1});
        }
    }
    g
}

#[derive(Default)]
struct Geo {
    p: Vec<P>,
    uv: Vec<[f32; 2]>,
    i: Vec<u32>,
    joints: Vec<u8>,
    weights: Vec<f32>,
}
impl Geo {
    fn face(&mut self, v: [Vec3; 4], bone: u8) {
        let start = self.p.len() as u32;
        let (u, w) = (v[0].distance(v[1]), v[1].distance(v[2]));
        self.p.extend(v.map(|p| p.to_array()));
        self.uv.extend([[0., w], [u, w], [u, 0.], [0., 0.]]);
        self.i.extend([0, 1, 2, 0, 2, 3].map(|i| start + i));
        for _ in v {
            self.joints.extend([bone, 0, 0, 0])
        }
    }
    fn block(&mut self, at: P, size: P, bone: u8) {
        for k in 0..3 {
            for s in [-1., 1.] {
                let v = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].map(|(x, y)| {
                    let mut a = Vec3::ZERO;
                    a[k] = s;
                    let h = if k == 2 { 0 } else { (k + 2) % 3 };
                    a[h] = x * s;
                    a[3 - k - h] = y * if k == 2 { 1. } else { -1. };
                    Vec3::from(at) + a * Vec3::from(size) * 0.5
                });
                self.face(v, bone);
            }
        }
    }
    fn prim(&self, g: &mut Glb, m: usize) -> Value {
        g.prim(&self.p, &self.uv, &self.i, Some(m))
    }
}
pub(crate) fn parts(g: &mut Glb, name: &str, blocks: &[(usize, P, P)]) -> usize {
    let mut prims = vec![];
    for m in 0..g.materials.len() {
        let mut geo = Geo::default();
        for &(mat, p, s) in blocks {
            if m == mat {
                geo.block(p, s, 0)
            }
        }
        if !geo.p.is_empty() {
            prims.push(geo.prim(g, m))
        }
    }
    assert!(prims.len() <= 2);
    g.mesh(name, prims)
}
pub(crate) fn place(g: &mut Glb, name: &str, at: P, mesh: usize, extras: Value) -> usize {
    g.node(json!({"name":name,"mesh":mesh,"translation":at,"extras":extras}))
}
pub(crate) fn fixed(g: &mut Glb, name: &str, at: P, size: P, m: usize) {
    let id = parts(g, name, &[(m, [0.; 3], size)]);
    place(g, name, at, id, json!({"light_static":true,"collider":"box","kind":"building"}));
}
fn spawn(g: &mut Glb, name: &str, at: P, id: usize) -> usize {
    place(g, name, at, id, json!({"spawn":name}))
}
// Lathed profiles run bottom to top. Close the ends with triangle fans.
fn vessel(g: &mut Glb, name: &str, colors: [usize; 2], profile: &[(f32, f32, usize)], details: &[(P, P)]) -> usize {
    let mut surfaces = [Geo::default(), Geo::default()];
    let point = |i: usize, &(y, radius, _): &(f32, f32, usize)| {
        let a = i as f32 * std::f32::consts::TAU / 16.;
        vec3(radius * a.cos(), y, radius * a.sin())
    };
    for i in 0..16 {
        let next = (i + 1) % 16;
        for pair in profile.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            surfaces[b.2].face([point(i, a), point(i, b), point(next, b), point(next, a)], 0);
        }
    }
    for (end, top) in [(&profile[0], false), (profile.last().unwrap(), true)] {
        let geo = &mut surfaces[0];
        let base = geo.p.len() as u32;
        for i in 0..16 {
            let p = point(i, end);
            geo.p.push(p.to_array());
            geo.uv.push([p.x, p.z]);
        }
        for i in 1..15 {
            geo.i.extend(if top { [base, base + i + 1, base + i] } else { [base, base + i, base + i + 1] });
        }
    }
    for &(p, s) in details {
        surfaces[1].block(p, s, 0);
    }
    let prims = surfaces.iter().zip(colors).map(|(geo, m)| geo.prim(g, m)).collect();
    g.mesh(name, prims)
}

pub(crate) fn grenade(w: &mut Glb) -> usize {
    vessel(
        w,
        "grenade",
        [STEEL, GOLD],
        &[
            (-0.05, 0.018, 0),
            (-0.04, 0.028, 0),
            (-0.012, 0.03, 0),
            (-0.006, 0.03, 1),
            (0.016, 0.028, 0),
            (0.03, 0.014, 0),
            (0.043, 0.014, 0),
        ],
        &[([0.008, 0.046, 0.], [0.046, 0.008, 0.016]), ([0.029, 0.019, 0.], [0.006, 0.05, 0.016])],
    )
}
fn explosives(w: &mut Glb) {
    let grenade = grenade(w);
    spawn(w, "item_grenade", [2.95, 0.95, -3.], grenade);
    let barrel = vessel(
        w,
        "barrel",
        [RED, GOLD],
        &[
            (-0.44, 0.29, 0),
            (-0.414, 0.29, 0),
            (-0.406, 0.276, 0),
            (-0.21, 0.276, 0),
            (-0.2, 0.29, 0),
            (-0.18, 0.29, 0),
            (-0.17, 0.276, 0),
            (-0.075, 0.276, 0),
            (0.055, 0.276, 1),
            (0.075, 0.276, 0),
            (0.095, 0.276, 1),
            (0.17, 0.276, 0),
            (0.18, 0.29, 0),
            (0.2, 0.29, 0),
            (0.21, 0.276, 0),
            (0.406, 0.276, 0),
            (0.414, 0.29, 0),
            (0.44, 0.29, 0),
            (0.44, 0.265, 0),
            (0.425, 0.265, 0),
        ],
        &[([0.15, 0.432, 0.], [0.064, 0.016, 0.064])],
    );
    for (i, x) in [8.95, 10.15, 11.35, 12.65].into_iter().enumerate() {
        let name = format!("barrel_{:02}", i + 1);
        spawn(w, &name, [x, 0.44, -6.15], barrel);
    }
    fixed(w, "blast_screen", [12., 0.6, -6.15], [0.2, 1.2, 1.8], CEMENT);
}

// One BC1 block per swatch. All corners of a face sample its centre.
const INK: usize = 0;
const BLUED: usize = 1;
const GUNMETAL: usize = 2;
const SILVER: usize = 3;
const EDGE: usize = 6;
const BRASS: usize = 4;
const LEATHER: usize = 5;
const ENAMEL: usize = 7;

pub(crate) fn item_palette(g: &mut Glb) -> usize {
    let colors = [
        [18, 22, 29, 255],
        [45, 55, 66, 255],
        [93, 114, 132, 255],
        [162, 188, 200, 255],
        [248, 165, 53, 255],
        [85, 42, 28, 255],
        [242, 245, 231, 255],
        [24, 116, 135, 255],
    ];
    let row = colors.map(|c| [c; 4]);
    let texture = g.png("item_colors", 32, 4, &row.as_flattened().as_flattened().repeat(4));
    g.material("item_colors", Some(texture))
}

// Work in millimetres. Rings wind counterclockwise seen from the positive axis.
#[derive(Default)]
struct Prop(Geo);
impl Prop {
    fn paint(&mut self, start: usize, color: usize) {
        self.0.uv[start..].fill([(color as f32 + 0.5) / 8., 0.5]);
    }
    fn block(&mut self, color: usize, at: P, size: P) {
        let start = self.0.p.len();
        self.0.block(at, size, 0);
        self.paint(start, color);
    }
    fn bridge(&mut self, a: &[Vec3], b: &[Vec3], colors: &[usize]) {
        assert_eq!(a.len(), b.len());
        for i in 0..a.len() {
            let j = (i + 1) % a.len();
            let start = self.0.p.len();
            self.0.face([a[i], a[j], b[j], b[i]], 0);
            self.paint(start, colors[i % colors.len()]);
        }
    }
    fn cap(&mut self, ring: &[Vec3], color: usize, reverse: bool) {
        let start = self.0.p.len();
        self.0.p.extend(ring.iter().map(|p| p.to_array()));
        self.0.uv.resize(self.0.p.len(), [0.; 2]);
        self.paint(start, color);
        for i in 1..ring.len() - 1 {
            let mut tri = [0, i, i + 1];
            if reverse {
                tri.reverse();
            }
            self.0.i.extend(tri.map(|j| (start + j) as u32));
        }
    }
    fn finish(
        mut self,
        g: &mut Glb,
        name: &str,
        mat: usize,
        budget: std::ops::RangeInclusive<usize>,
        lo: P,
        hi: P,
    ) -> usize {
        assert!(budget.contains(&(self.0.i.len() / 3)));
        // Keep the original box arithmetic at the extrema. World physics uses these exact floats.
        for p in &mut self.0.p {
            for k in 0..3 {
                let v = p[k] / 1000.;
                p[k] = if (v - lo[k]).abs() < 1e-7 {
                    lo[k]
                } else if (v - hi[k]).abs() < 1e-7 {
                    hi[k]
                } else {
                    v
                };
                assert!((lo[k]..=hi[k]).contains(&p[k]));
            }
        }
        for k in 0..3 {
            assert!(self.0.p.iter().any(|p| p[k] == lo[k]));
            assert!(self.0.p.iter().any(|p| p[k] == hi[k]));
        }
        let prim = self.0.prim(g, mat);
        g.mesh(name, vec![prim])
    }
}

pub(crate) fn pistol(g: &mut Glb, mat: usize) -> usize {
    let mut gun = Prop::default();
    let slide =
        |z| [(-21., 35.), (21., 35.), (21., 63.), (14., 72.), (-14., 72.), (-21., 63.)].map(|(x, y)| vec3(x, y, z));
    gun.bridge(&slide(-180.), &slide(54.), &[INK, GUNMETAL, SILVER, GUNMETAL, SILVER, GUNMETAL]);
    gun.cap(&slide(-180.), BLUED, true);
    gun.cap(&slide(54.), BLUED, false);
    let muzzle = |r: f32, z| {
        std::array::from_fn::<_, 12, _>(|i| {
            let a = i as f32 * std::f32::consts::TAU / 12.;
            vec3(r * a.cos(), 50. + r * a.sin(), z)
        })
    };
    gun.bridge(&muzzle(13., -185.), &muzzle(13., -179.), &[BLUED]);
    gun.bridge(&muzzle(8., -185.), &muzzle(13., -185.), &[SILVER]);
    gun.bridge(&muzzle(8., -181.), &muzzle(8., -185.), &[INK]);
    gun.cap(&muzzle(8., -181.), INK, true);
    gun.block(BLUED, [0., 28., -61.], [40., 17., 222.]);
    gun.block(INK, [0., 34., -61.], [41., 3., 222.]);
    // Chamber, port lip, rear plate and three sight dots.
    gun.block(INK, [4., 67., -55.], [35., 11., 49.]);
    gun.block(SILVER, [4., 68., -52.], [29., 10., 37.]);
    gun.block(INK, [0., 53., 54.], [26., 29., 2.]);
    gun.block(INK, [0., 77., -166.], [7., 11., 13.]);
    gun.block(BRASS, [0., 78., -159.], [5., 6., 2.]);
    for s in [-1., 1.] {
        gun.block(INK, [s * 11., 77., 39.], [12., 11., 18.]);
        gun.block(EDGE, [s * 11., 78., 48.], [6., 5., 2.]);
        for i in 0..6 {
            let z = 1. + i as f32 * 8.;
            let start = gun.0.p.len();
            gun.0.face(
                [vec3(21.5, 38., z), vec3(21.5, 63., z + 6.), vec3(21.5, 63., z + 10.), vec3(21.5, 38., z + 4.)]
                    .map(|v| vec3(v.x * s, v.y, if s > 0. { v.z } else { 51. - v.z })),
                0,
            );
            gun.paint(start, INK);
        }
    }
    let grip = |y, z: f32, w: f32| [(-w, -27.), (-w, 27.), (w, 27.), (w, -27.)].map(|(x, d)| vec3(x, y, z + d));
    gun.bridge(&grip(-62., 12., 19.), &grip(23., -3., 20.), &[LEATHER, BLUED, LEATHER, BLUED]);
    gun.block(INK, [0., -65., 12.], [45., 10., 60.]);
    gun.block(BLUED, [0., -8., -78.], [16., 56., 8.]);
    gun.block(BLUED, [0., -32., -51.], [16., 8., 54.]);
    gun.block(INK, [0., 4., -50.], [9., 33., 8.]);
    gun.block(INK, [0., -11., -53.], [9., 6., 11.]);
    gun.finish(g, "pistol", mat, 250..=450, [-0.0225, -0.07, -0.185], [0.0225, 0.055 + 0.0275, 0.055])
}

pub(crate) fn sword(g: &mut Glb, mat: usize) -> usize {
    let mut blade = Prop::default();
    let section = |z, w: f32| {
        [
            (35., 0.),
            (22., 10.),
            (10., 10.),
            (6., 5.),
            (-6., 5.),
            (-10., 10.),
            (-22., 10.),
            (-35., 0.),
            (-22., -10.),
            (-10., -10.),
            (-6., -5.),
            (6., -5.),
            (10., -10.),
            (22., -10.),
        ]
        .map(|(x, y)| vec3(x * w, y * w, z))
    };
    let shoulder = section(-1050., 0.72);
    blade.bridge(&shoulder, &section(-205., 1.), &[EDGE, SILVER, GUNMETAL, BLUED, GUNMETAL, SILVER, EDGE]);
    for i in 0..14 {
        blade.cap(
            &[shoulder[(i + 1) % 14], shoulder[i], vec3(0., 0., -1200.)],
            if i % 7 == 3 { GUNMETAL } else { EDGE },
            false,
        );
    }
    let guard = |x, h: f32, z: f32| [(-h, -16.), (h, -16.), (h, 16.), (-h, 16.)].map(|(y, d)| vec3(x, y, z + d));
    for (a, b) in [(-160., -38.), (38., 160.)] {
        let ring = |x: f32| if x.abs() > 100. { guard(x, 13., -238.) } else { guard(x, 24., -202.) };
        blade.bridge(&ring(a), &ring(b), &[BRASS]);
        let left = a < 0.;
        blade.cap(&ring(if left { a } else { b }), LEATHER, left);
    }
    blade.block(BRASS, [0., 0., -200.], [80., 60., 55.]);

    let ring = |z, r: f32| {
        std::array::from_fn::<_, 8, _>(|i| {
            let a = i as f32 * std::f32::consts::FRAC_PI_4;
            vec3(r * a.cos(), r * a.sin(), z)
        })
    };
    let mut last = ring(-173., 22.);
    for (z, r, color) in [
        (-145., 21., BRASS),
        (-115., 23., LEATHER),
        (-106., 21., INK),
        (-76., 23., LEATHER),
        (-67., 21., INK),
        (62., 21., LEATHER),
        (72., 22., INK),
        (101., 21., LEATHER),
        (125., 30., BRASS),
        (160., 18., BRASS),
    ] {
        let next = ring(z, r);
        blade.bridge(&last, &next, &[color]);
        last = next;
    }
    blade.cap(&last, LEATHER, false);
    blade.finish(g, "sword", mat, 120..=250, [-0.16, -0.03, -1.2], [0.16, 0.03, -0.02 + 0.18])
}

pub(crate) fn cup(g: &mut Glb, mat: usize) -> usize {
    let mut mug = Prop::default();
    let ring = |y, r: f32| {
        std::array::from_fn::<_, 12, _>(|i| {
            let a = i as f32 * std::f32::consts::TAU / 12.;
            vec3(r * a.cos(), y, -r * a.sin())
        })
    };
    let mut last = ring(-70., 37.);
    mug.cap(&last, EDGE, true);
    for (y, r, color) in [
        (-62., 44., ENAMEL),
        (-42., 45., ENAMEL),
        (59., 50., EDGE),
        (72.5, 50., ENAMEL),
        (72.5, 44., ENAMEL),
        (63., 44., EDGE),
    ] {
        let next = ring(y, r);
        mug.bridge(&last, &next, &[color]);
        last = next;
    }
    // Slightly overlap the inner wall so coarse detail keeps the coffee a separate surface.
    let coffee = ring(60., 41.);
    mug.bridge(&ring(62., 44.5), &coffee, &[LEATHER]);
    mug.cap(&coffee, LEATHER, false);
    let handle = |x: f32, y, dx: f32, dy: f32| {
        [(1., 9.), (1., -9.), (-1., -9.), (-1., 9.)].map(|(s, z)| vec3(x + s * dx, y + s * dy, z))
    };
    let mut prev = handle(40., -41., 0., -7.);
    for next in [
        handle(69., -41., 4., -7.),
        handle(77., -33., 9., -3.),
        handle(77., 32., 9., 3.),
        handle(69., 41., 4., 7.),
        handle(42., 41., 0., 7.),
    ] {
        mug.bridge(&prev, &next, &[ENAMEL]);
        prev = next;
    }
    mug.finish(g, "cup", mat, 150..=250, [-0.05, -0.07, -0.05], [0.066 + 0.02, 0.071 + 0.0015, 0.05])
}

fn world() -> Glb {
    let mut g = palette(false);
    let w = &mut g;
    fixed(w, "yard", [0., -0.15, 0.], [40., 0.3, 40.], CEMENT);
    for s in [-1., 1.] {
        fixed(w, "boundary", [19.9 * s, 0.55, 0.], [0.2, 1.1, 40.], BRICK);
        fixed(w, "boundary", [0., 0.55, 19.9 * s], [39.6, 1.1, 0.2], BRICK);
        // Keeps players and things in. No mesh, so nothing is drawn; such a node is a 2 m cube before scaling.
        for (at, half) in [([20.3 * s, 10., 0.], [0.5, 10.3, 21.]), ([0., 10., 20.3 * s], [21., 10.3, 0.5])] {
            w.node(json!({"name":"barrier","translation":at,"scale":half,"extras":{"collider":"box"}}));
        }
        for i in -2..=2 {
            let d = i as f32 * 8.;
            for [x, z] in [[d, s * 19.8], [s * 19.8, d]] {
                fixed(w, "pier", [x, 0.8, z], [0.45, 1.6, 0.45], STONE);
                fixed(w, "cap", [x, 1.65, z], [0.52, 0.1, 0.52], CEMENT);
            }
        }
    }
    for i in 0..5 {
        let h = (i + 1) as f32 * 0.2;
        fixed(w, "step", [-15., h * 0.5, -7.2 - i as f32 * 0.4], [2., h, 0.4], CEMENT);
    }
    fixed(w, "landing", [-15., 0.5, -10.5], [2., 1., 3.], BRICK);
    for (x, deg) in [(-11., 20f32), (-8., 35.), (-5., 55.)] {
        let mut a = Geo::default();
        a.block([0.; 3], [2., 0.12, 3.], 0);
        let q = Quat::from_rotation_x(deg.to_radians());
        for p in &mut a.p {
            *p = (q * Vec3::from(*p)).to_array()
        }
        let mut edge = Geo::default();
        for side in [-0.945, 0.945] {
            edge.block([side, 0.061, 0.], [0.11, 0.002, 3.], 0);
        }
        for p in &mut edge.p {
            *p = (q * Vec3::from(*p)).to_array();
        }
        let prim = a.prim(w, CEMENT);
        let trim = edge.prim(w, GOLD);
        let id = w.mesh("ramp", vec![prim, trim]);
        let y = -(q * vec3(0., 0.06, 1.5)).y;
        place(w, &format!("ramp{deg}"), [x, y, -10.], id, json!({"light_static":true,"collider":"mesh"}));
    }
    // A passage only a crouched player (1.0 m) fits through: 1.25 m under the beam.
    for x in [-13.8, -12.2] {
        fixed(w, "crawl_side", [x, 1., 6.], [0.4, 2., 2.], BRICK)
    }
    fixed(w, "crawl_top", [-13., 1.625, 6.], [1.2, 0.75, 2.], WOOD);
    for x in [-12., -8.] {
        fixed(w, "jamb", [x, 1.5, -3.], [2.6, 3., 0.3], BRICK)
    }
    fixed(w, "lintel", [-10., 2.6, -3.], [1.4, 0.8, 0.3], CEMENT);
    let door = parts(
        w,
        "door",
        &[
            (WOOD, [0.59, 1.09, 0.], [1.18, 2.18, 0.08]),
            (STEEL, [1.04, 1., 0.], [0.16, 0.06, 0.12]),
            (STEEL, [0.59, 0.22, 0.], [1.18, 0.09, 0.09]),
            (STEEL, [0.59, 1.95, 0.], [1.18, 0.09, 0.09]),
        ],
    );
    spawn(w, "door_01", [-10.59, 0., -3.], door);
    fixed(w, "backstop", [10., 2., -18.], [12., 4., 0.65], BRICK);
    for x in [4., 16.] {
        fixed(w, "lane", [x, 0.48, -10.], [0.24, 0.96, 15.], CEMENT)
    }
    for x in [6., 10., 14.] {
        for z in [-4., -8., -12.] {
            fixed(w, "mark", [x, 0.005, z], [2., 0.01, 0.08], GOLD)
        }
    }
    let target = parts(
        w,
        "bullseye",
        &[
            (WHITE, [0.; 3], [0.9, 0.9, 0.08]),
            (RED, [0., 0., 0.046], [0.63, 0.63, 0.014]),
            (WHITE, [0., 0., 0.058], [0.41, 0.41, 0.014]),
            (RED, [0., 0., 0.068], [0.2, 0.2, 0.014]),
        ],
    );
    for (i, x) in [6., 10., 14.].into_iter().enumerate() {
        let z = -9. - i as f32 * 3.;
        fixed(w, "support", [x, 0.75, z - 0.1], [0.12, 1.5, 0.12], WOOD);
        spawn(w, &format!("target_{:02}", i + 1), [x, 1.5, z], target);
    }
    fixed(w, "table", [2., 0.85, -3.], [2.4, 0.1, 1.], WOOD);
    for x in [1., 3.] {
        fixed(w, "trestle", [x, 0.4, -3.], [0.12, 0.8, 0.85], STEEL)
    }
    fixed(w, "stand", [4., 0.1, -2.], [0.7, 0.2, 0.6], WOOD);
    let mat = item_palette(w);
    let gun = pistol(w, mat);
    let pistol = spawn(w, "item_pistol", [1.55, 0.97, -3.], gun);
    w.nodes[pistol]["children"] = json!([w.nodes.len()]);
    w.nodes.push(json!({"name":"muzzle","translation":[0.,0.05,-0.185]}));
    let blade = sword(w, mat);
    let sword = spawn(w, "item_sword", [4., 0.36, -2.], blade);
    // Combat sweeps down local -Z. Only the stand holds it upright.
    w.nodes[sword]["rotation"] = json!(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2).to_array());
    let cup = cup(w, mat);
    spawn(w, "item_cup", [2.5, 0.97, -3.], cup);
    explosives(w);
    let mut boards = vec![(WOOD, [0.; 3], [0.56, 0.6, 0.56])];
    for s in [-0.27, 0.27] {
        for t in [-0.27, 0.27] {
            boards.push((STEEL, [s, t, 0.], [0.06, 0.06, 0.6]));
            boards.push((WOOD, [0., t, s], [0.54, 0.06, 0.06]))
        }
    }
    let id = parts(w, "crate", &boards);
    for i in 0..10 {
        let p = if i < 6 {
            [-5., 0.3 + i as f32 * 0.6, 5.]
        } else {
            [[-7., 0.3, 4.], [-8., 0.3, 6.], [-4., 0.3, 7.], [-6., 0.3, 8.]][i - 6]
        };
        spawn(w, &format!("crate_{:02}", i + 1), p, id);
    }
    let mut ball = Geo::default();
    for i in 0..12 {
        for j in 0..8 {
            let p = |a: i32, b: i32| {
                let t = a as f32 * std::f32::consts::TAU / 12.;
                let y = (b - 4) as f32 * std::f32::consts::PI / 8.;
                vec3(t.cos() * y.cos(), y.sin(), t.sin() * y.cos()) * 0.25
            };
            ball.face([p(i, j), p(i, j + 1), p(i + 1, j + 1), p(i + 1, j)], 0);
            if j == 0 {
                ball.i.truncate(ball.i.len() - 3)
            } else if j == 7 {
                ball.i.drain(ball.i.len() - 6..ball.i.len() - 3);
            }
        }
    }
    let prim = ball.prim(w, RED);
    let id = w.mesh("ball", vec![prim]);
    spawn(w, "ball_01", [-3., 0.25, 4.], id);
    for (name, m, p, s, kind, n, t) in [
        ("glass_01", GLASS, [6., 1., -5.], [1.5, 2., 0.05], "glass", 20, 0.5),
        ("box_wood_01", WOOD, [10., 0.45, -5.], [0.9, 0.9, 0.9], "wood", 12, 3.5),
        ("wall_brick_01", BRICK, [14., 1., -5.], [2.6, 2., 0.3], "brick", 24, 8.),
    ] {
        let id = parts(w, kind, &[(m, [0.; 3], s)]);
        place(
            w,
            name,
            p,
            id,
            json!({"spawn":name,"breakable":true,"break_material":kind,"break_pieces":n,"break_threshold":t,"break_anchor":kind!="wood","break_event":format!("{kind}_broken")}),
        );
    }
    fixed(w, "post", [10., 0.55, 12.], [4., 1.1, 0.45], WOOD);
    fixed(w, "canopy", [10., 2.85, 12.], [4.6, 0.2, 3.], RED);
    for x in [8.2, 11.8] {
        fixed(w, "column", [x, 1.4, 12.], [0.16, 2.8, 0.16], STEEL)
    }
    for s in [-1., 1.] {
        for (p, size) in [([s, 0.004, 9.], [0.09, 0.008, 2.]), ([0., 0.004, 9. + s], [2.09, 0.008, 0.09])] {
            let mesh = parts(w, "checkpoint paint", &[(GOLD, [0.; 3], size)]);
            place(w, "checkpoint paint", p, mesh, json!({"light_static":true}));
        }
    }
    for (name, p) in [
        ("player", [0., 0., 2.]),
        ("npc_guard", [10., 0., 11.]),
        ("npc_walker", [5., 0., 6.]),
        ("route_01", [5., 0., 6.]),
        ("route_02", [14., 0., 6.]),
        ("route_03", [14., 0., 15.]),
        ("route_04", [5., 0., 15.]),
        ("checkpoint_01", [0., 0., 9.]),
    ] {
        w.node(json!({"name":name,"translation":p,"extras":{"spawn":name}}));
    }
    let mut stone = Geo::default();
    stone.block([0.; 3], [6., 2.5, 0.4], 0);
    // Avoid sampling only mortar at the eight subdivision intervals.
    for uv in &mut stone.uv {
        uv[0] *= 0.625;
        uv[1] *= 0.625;
    }
    let face = stone.prim(w, STONE);
    let id = w.mesh("masonry", vec![face]);
    place(
        w,
        "stone_wall",
        [-11., 1.25, 15.],
        id,
        json!({"kind":"building","light_static":true,"collider":"mesh","height_map":"stone","displace_scale":0.11,"subdivisions":3,"displace_mode":"geometry"}),
    );
    let mut tuft = Geo::default();
    for i in 0..4 {
        let a = i as f32 * 2.4;
        let d = vec3(a.cos(), 0., a.sin());
        let v = d.cross(Vec3::Y) * 0.035;
        tuft.face([-v, v, d * 0.14 + Vec3::Y * 0.23 + v * 0.1, d * 0.14 + Vec3::Y * 0.23 - v * 0.1], 0);
    }
    let prim = tuft.prim(w, GRASS);
    let id = w.mesh("Tuft", vec![prim]);
    place(w, "tuft", [-11., 0.01, 12.], id, json!({"kind":"plant"}));
    let mut lawn = Geo::default();
    lawn.face([vec3(-3., 0., 2.), vec3(3., 0., 2.), vec3(3., 0., -2.), vec3(-3., 0., -2.)], 0);
    let prim = lawn.prim(w, GRASS);
    let id = w.mesh("lawn", vec![prim]);
    place(
        w,
        "lawn",
        [-11., 0.01, 12.],
        id,
        json!({"kind":"building","light_static":true,"scatter_mesh":"Tuft","scatter_seed":17,"scatter_density":14,"scatter_scale_min":0.65,"scatter_scale_max":1.45,"scatter_spacing":0.12}),
    );
    g
}
const BODY: [(&str, usize, P); 17] = [
    ("hips", 0, [0., 0.96, 0.]),
    ("spine", 0, [0., 1.04, 0.]),
    ("chest", 1, [0., 1.25, 0.]),
    ("neck", 2, [0., 1.45, 0.]),
    ("head", 3, [0., 1.5, 0.]),
    ("upper_arm_l", 2, [-0.24, 1.39, 0.]),
    ("lower_arm_l", 5, [-0.24, 1.1, 0.]),
    ("hand_l", 6, [-0.24, 0.85, 0.]),
    ("upper_arm_r", 2, [0.24, 1.39, 0.]),
    ("lower_arm_r", 8, [0.24, 1.1, 0.]),
    ("hand_r", 9, [0.24, 0.85, 0.]),
    ("upper_leg_l", 0, [-0.1, 0.96, 0.]),
    ("lower_leg_l", 11, [-0.1, 0.53, 0.]),
    ("foot_l", 12, [-0.1, 0.1, 0.]),
    ("upper_leg_r", 0, [0.1, 0.96, 0.]),
    ("lower_leg_r", 14, [0.1, 0.53, 0.]),
    ("foot_r", 15, [0.1, 0.1, 0.]),
];
const ARMS: [(&str, usize, P); 13] = [
    ("root", 0, [0.; 3]),
    ("upper_arm_l", 0, [-0.255, -0.31, 0.06]),
    ("lower_arm_l", 1, [-0.309, -0.145, -0.236]),
    ("hand_l", 2, [-0.15, -0.15, -0.42]),
    ("palm_l", 3, [-0.15, -0.15, -0.42]),
    ("fingers_l", 4, [-0.182, -0.15, -0.444]),
    ("tips_l", 5, [-0.14, -0.15, -0.46]),
    ("upper_arm_r", 0, [0.255, -0.31, 0.06]),
    ("lower_arm_r", 7, [0.309, -0.145, -0.236]),
    ("hand_r", 8, [0.15, -0.15, -0.42]),
    ("palm_r", 9, [0.15, -0.15, -0.42]),
    ("fingers_r", 10, [0.182, -0.15, -0.444]),
    ("tips_r", 11, [0.14, -0.15, -0.46]),
];

// Blend down the chain, skipping the weapon socket at the wrist. The last section closes inside the next solid.
fn tube(geo: &mut Geo, rings: &[(Vec3, f32, f32, f32, usize)]) {
    let mut previous = [Vec3::ZERO; 8];
    for (i, &(center, width, height, joint, trim)) in rings.iter().enumerate() {
        let axis = (rings[(i + 1).min(rings.len() - 1)].0 - rings[i.saturating_sub(1)].0).normalize();
        let x = axis.cross(Vec3::Y).normalize();
        let y = x.cross(axis);
        let points = std::array::from_fn(|k| {
            let angle = (k as f32 + 0.5) * std::f32::consts::FRAC_PI_4;
            center + x * width * angle.cos() + y * height * angle.sin()
        });
        let mut face = |v, weights: [f32; 4]| {
            let start = geo.uv.len();
            geo.face(v, 0);
            for (k, w) in weights.into_iter().enumerate() {
                let a = w as u8;
                let b = w.fract();
                let n = (start + k) * 4;
                let next = if b == 0. {
                    a
                } else if matches!(a, 2 | 8) {
                    a + 2
                } else {
                    a + 1
                };
                geo.joints[n..n + 2].copy_from_slice(&[a, next]);
                geo.weights.extend([1. - b, b, 0., 0.]);
                match trim {
                    1 => geo.uv[start + k] = [0.88, 0.25],
                    2 => geo.uv[start + k] = [0.88, 0.75],
                    _ => {}
                }
            }
        };
        if i > 0 {
            let prev = rings[i - 1].3;
            for k in 0..8 {
                let l = (k + 1) % 8;
                face([previous[k], points[k], points[l], previous[l]], [prev, joint, joint, prev]);
            }
        }
        if i == 0 || i + 1 == rings.len() {
            for k in [1, 3, 5] {
                let mut v = [points[0], points[k], points[k + 1], points[k + 2]];
                if i > 0 {
                    v.reverse();
                }
                face(v, [joint; 4]);
            }
        }
        previous = points;
    }
}

fn sleeves() -> [Geo; 2] {
    let mut skin = Geo::default();
    let mut cloth = Geo::default();
    for (j, s) in [(1, -1.), (7, 1.)] {
        let shoulder = Vec3::from(ARMS[j].2);
        let elbow = Vec3::from(ARMS[j + 1].2);
        let grip = Vec3::from(ARMS[j + 2].2);
        let at = |x: f32, y, z| grip + vec3(s * x, y, z);
        let wrist = at(0.029, 0., 0.055);
        let b = j as f32;
        let mut rings = vec![];
        for (t, r, w, trim) in [
            (-1., 0.076, 0., 0),
            (-0.38, 0.072, 0., 0),
            (-0.18, 0.066, 0.15, 0),
            (0., 0.069, 0.48, 0),
            (0.22, 0.066, 0.85, 0),
            (0.34, 0.068, 1.06, 0),
            (0.48, 0.058, 1.21, 0),
            (0.54, 0.062, 1.3, 0),
            (0.61, 0.056, 1.4, 0),
            (0.7, 0.05, 1.52, 0),
            (0.73, 0.054, 1.58, 0),
            (0.78, 0.051, 1.66, 1),
            (0.82, 0.051, 1.72, 2),
            (0.96, 0.048, 1.9, 1),
            (1., 0.041, 1.98, 1),
        ] {
            let p = elbow.lerp(if t < 0. { shoulder } else { wrist }, f32::abs(t));
            rings.push((p, r, r * 1.05, b + w, trim));
        }
        tube(&mut cloth, &rings);
        let hand = b + 3.;
        tube(
            &mut skin,
            &[
                (at(0.045, 0., 0.086), 0.033, 0.037, b + 1.72, 0),
                (wrist, 0.032, 0.036, hand, 0),
                (at(0.032, 0., 0.022), 0.026, 0.048, hand, 0),
                (at(0.037, 0., -0.012), 0.021, 0.052, hand, 0),
                (at(0.032, 0., -0.024), 0.018, 0.05, hand + 0.4, 0),
                (at(0.014, 0., -0.038), 0.016, 0.048, hand + 1., 0),
                (at(-0.01, 0., -0.04), 0.016, 0.046, hand + 1.5, 0),
                (at(-0.032, 0., -0.029), 0.014, 0.043, hand + 2., 0),
                (at(-0.037, 0., -0.006), 0.011, 0.038, hand + 2., 0),
            ],
        );
        tube(
            &mut skin,
            &[
                (at(0.018, 0.011, 0.047), 0.022, 0.024, hand, 0),
                (at(-0.013, 0.023, 0.034), 0.019, 0.02, hand, 0),
                (at(-0.036, 0.032, 0.012), 0.016, 0.017, hand, 0),
                (at(-0.04, 0.033, -0.015), 0.012, 0.014, hand, 0),
            ],
        );
    }
    assert!((skin.i.len() + cloth.i.len()) / 3 <= 1200);
    [skin, cloth]
}

// Preserve the weapon path in camera space. Counter-rotate the grip against
// the two arm joints, so bending the elbow never steers the muzzle.
fn arm_motion(clip: &str, t: f32, j: usize) -> (Vec3, Quat) {
    if j == 0 {
        return (Vec3::ZERO, Quat::IDENTITY);
    }
    let right = j >= 7;
    let base = if right { 7 } else { 1 };
    let s = if right { 1. } else { -1. };
    let phase = t * std::f32::consts::TAU;
    let pulse = (phase * 0.5).sin();
    let sword = right && clip.starts_with("sword_");
    let cup = right && matches!(clip, "cup_idle" | "use");
    let mut r = vec3(0.25 + 0.018 * phase.sin(), if right { 0.26 } else { -0.22 }, 0.);
    let mut offset = Vec3::ZERO;
    if sword {
        r.x += 0.22;
        r.y -= 0.18;
    }
    match clip {
        "pistol_fire" if right => {
            let kick = (t * 4.).min((1. - t) * (4. / 3.));
            r.x += 0.32 * kick;
            offset.z = 0.06 * kick;
        }
        "pistol_reload" if right => {
            r.x += 0.4 * pulse;
            r.y += 0.1 * pulse;
        }
        "sword_swing" if right => {
            r.x -= 0.3 * pulse;
            offset.z = -0.17 * pulse;
            r.y += 1.15 * pulse * (t * 2. - 0.55);
            r.z = -0.65 * pulse;
        }
        "use" if !right => {
            offset.z = -0.22 * pulse;
            r.y -= 0.22 * pulse;
        }
        "grenade_hold" | "grenade_throw" if right => {
            let reach = if clip == "grenade_hold" { 0. } else { (t / 0.4).min(1.) };
            offset = vec3(0.13, 0.107, 0.075).lerp(vec3(-0.08, 0.116, -0.17), reach);
            if t > 0.4 && clip == "grenade_throw" {
                offset *= (1. - t) / 0.6;
            }
        }
        _ if cup => {
            let sip = if clip == "use" { pulse } else { 0. };
            r = vec3(0.32 * sip, 0., 0.);
            offset = vec3(-0.06 - 0.08 * sip, 0.12 - 0.05 * sip, -0.015 + 0.09 * sip);
        }
        _ => {}
    }
    let rotation = Quat::from_euler(glam::EulerRot::XYZ, r.x, r.y, r.z);
    let mut grip = vec3(s * 0.21, -0.26, -0.08) + offset + rotation * vec3(0., 0., -0.34);
    if clip == "idle" || (!right && clip != "use") {
        grip = vec3(s * 0.147, -0.158 + 0.003 * phase.sin(), -0.43);
        if !right && clip == "sword_swing" {
            grip += vec3(-0.068, -0.058, 0.01) * pulse;
        }
        if !right && clip == "pistol_reload" {
            grip = grip.lerp(vec3(0.088, -0.126, -0.385), pulse);
        }
    }
    let palm = if clip == "idle" || !right {
        let relaxed = if clip == "pistol_reload" { 1. - pulse } else { 1. };
        Quat::from_rotation_z(s * 0.12 * relaxed) * Quat::from_rotation_x(-0.24 * relaxed)
    } else if sword {
        // Roll around the hilt so the cuff follows the forearm through the swing.
        Quat::from_rotation_z(1.35) * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)
    } else {
        Quat::IDENTITY
    };
    let shoulder = Vec3::from(ARMS[base].2);
    let elbow = Vec3::from(ARMS[base + 1].2);
    let rest = Vec3::from(ARMS[base + 2].2);
    let wrist = vec3(0.029 * s, 0., 0.055);
    let shift = if cup { vec3(0.066, 0., 0.) } else { Vec3::ZERO };
    let target = grip + rotation * (shift + palm * wrist);
    let lift = if sword { 0.04 } else { 0. };
    let bend = elbow + (target - rest - wrist) * 0.46 + Vec3::Y * (lift + 0.004 * phase.sin());
    let upper = Quat::from_rotation_arc((elbow - shoulder).normalize(), (bend - shoulder).normalize());
    let axis = (rest + wrist - elbow).normalize();
    let direction = (target - bend).normalize();
    let mut lower = Quat::from_rotation_arc(axis, direction);
    if sword {
        // Share the twist with the forearm so blended cuff rings keep their thickness.
        let hand = rotation * palm;
        lower = lower.slerp(Quat::from_rotation_arc(hand * axis, direction) * hand, 0.7);
    }
    let open = match clip {
        "grenade_throw" if right => ((t - 0.3) * 10.).clamp(0., 1.),
        "grenade_hold" | "grenade_idle" if right => 0.16,
        _ if cup => 0.4,
        "use" if !right => pulse,
        "idle" => 0.8,
        "pistol_reload" if !right => 0.73 - 0.4 * pulse,
        _ if !right => 0.73,
        _ => 0.,
    };
    match j - base {
        0 => (Vec3::ZERO, upper),
        1 => (upper.inverse() * (bend - shoulder) - (elbow - shoulder), upper.inverse() * lower),
        2 => (lower.inverse() * (grip - bend) - (rest - elbow), lower.inverse() * rotation),
        3 => (shift, palm),
        _ => (Vec3::ZERO, Quat::from_rotation_y(-s * open)),
    }
}

fn costume(arms: bool) -> [Geo; 2] {
    if arms {
        return sleeves();
    }
    let mut meshes = [Geo::default(), Geo::default()];
    // Skin, uniform, dark leather and brass share two texture slots.
    let mut add = |color: usize, j: u8, p: P, s: P| {
        let geo = &mut meshes[color.min(1)];
        let start = geo.uv.len();
        geo.block(p, s, j);
        for uv in &mut geo.uv[start..] {
            match color {
                1 => uv[0] *= 0.6,
                2 => *uv = [0.88, 0.25],
                3 => *uv = [0.88, 0.75],
                _ => {}
            }
        }
    };
    add(2, 0, [0., 0.97, 0.], [0.38, 0.17, 0.24]);
    add(1, 1, [0., 1.14, 0.], [0.35, 0.24, 0.23]);
    add(1, 2, [0., 1.336, 0.], [0.4, 0.224, 0.25]);
    add(2, 1, [0., 1.065, 0.], [0.37, 0.055, 0.25]);
    add(3, 1, [0., 1.065, -0.13], [0.09, 0.047, 0.016]);
    add(3, 2, [0.11, 1.36, -0.13], [0.062, 0.045, 0.012]);
    add(2, 2, [0., 1.335, -0.127], [0.016, 0.22, 0.009]);
    add(0, 3, [0., 1.475, 0.], [0.125, 0.14, 0.13]);
    add(0, 4, [0., 1.602, 0.], [0.208, 0.217, 0.204]);
    add(0, 4, [0., 1.584, -0.11], [0.038, 0.043, 0.035]);
    add(2, 4, [0., 1.63, 0.08], [0.218, 0.163, 0.085]);
    add(1, 4, [0., 1.713, 0.], [0.24, 0.074, 0.243]);
    add(2, 4, [0., 1.676, -0.092], [0.245, 0.018, 0.18]);
    add(3, 4, [0., 1.712, -0.125], [0.042, 0.042, 0.012]);
    add(2, 4, [0., 1.543, -0.103], [0.066, 0.009, 0.005]);
    for side in 0..2 {
        let sign = side as f32 * 2. - 1.;
        let j = 5 + side * 3;
        let x = sign * 0.24;
        add(0, 4, [sign * 0.109, 1.6, 0.], [0.034, 0.064, 0.045]);
        add(2, 4, [sign * 0.05, 1.617, -0.104], [0.026, 0.02, 0.008]);
        add(1, j, [x, 1.261, 0.], [0.126, 0.34, 0.166]);
        add(3, j, [x, 1.31, 0.], [0.13, 0.035, 0.17]);
        add(1, j + 1, [x, 0.985, 0.], [0.112, 0.284, 0.125]);
        add(2, j + 1, [x, 0.88, 0.], [0.12, 0.048, 0.13]);
        add(0, j + 2, [x, 0.8, 0.], [0.092, 0.154, 0.113]);
        let j = j + 6;
        let x = sign * 0.1;
        add(2, j, [x, 0.74, 0.], [0.164, 0.476, 0.197]);
        add(2, j + 1, [x, 0.32, 0.], [0.14, 0.47, 0.153]);
        add(1, j + 1, [x, 0.216, 0.], [0.15, 0.046, 0.16]);
        add(2, j + 2, [x, 0.068, -0.047], [0.162, 0.136, 0.27]);
    }
    meshes
}

fn motion(clip: &str, t: f32, j: usize) -> (Vec3, Quat) {
    let phase = t * std::f32::consts::TAU;
    let pulse = (phase * 0.5).sin();

    let mut delta = Vec3::ZERO;
    let mut r = Vec3::ZERO;
    match clip {
        "walk" | "run" => {
            let run = clip == "run";
            let stride = if run { 0.525 } else { 0.325 };
            let height = if run { 0.66 } else { 0.774 };
            let bob = if run { 0.105 } else { 0.063 };
            let h = height + bob * phase.sin().powi(2);
            if j == 0 {
                delta.y = h - 0.86
            }
            if j == 2 {
                r.y = 0.105 * phase.cos()
            }
            if (5..=10).contains(&j) {
                let swing = if j < 8 { -1. } else { 1. };
                match (j - 5) % 3 {
                    0 => r.x = swing * phase.cos() * if run { 0.66 } else { 0.35 },
                    1 => r.x = if run { 1.1 } else { 0.18 },
                    _ => {}
                }
            }
            if j >= 11 {
                // Two-link IK keeps the planted foot level at constant ground speed.
                let u = (t + if j >= 14 { 0.5 } else { 0. }) % 1.;
                let (z, lift) = if u < 0.5 {
                    (stride * (4. * u - 1.), 0.)
                } else {
                    let a = (u - 0.5) * std::f32::consts::TAU;
                    (stride * a.cos(), a.sin() * if run { 0.24 } else { 0.135 })
                };
                let bend = ((h - lift).hypot(z) / 0.86).min(1.).acos();
                let thigh = (-z).atan2(h - lift) + bend;
                r.x = match (j - 11) % 3 {
                    0 => thigh,
                    1 => -2. * bend,
                    _ => 2. * bend - thigh,
                };
            }
        }
        "talk" => match j {
            4 => {
                r.x = 0.13 * (phase * 2.).sin();
                r.y = 0.22 * phase.sin()
            }
            8 => r.x = 0.5 * pulse,
            9 => r.x = 1.25 * pulse,
            6 => r.x = 0.55 * pulse,
            _ => {}
        },
        "react" => {
            if j == 2 {
                r.x = 0.45 * pulse;
                r.z = 0.18 * pulse
            }
        }
        "death" => {
            if j == 0 {
                r.x = std::f32::consts::FRAC_PI_2 * t * t;
                // Pivot on the heel until the back takes the weight.
                let (sin, cos) = r.x.sin_cos();
                let hip = BODY[0].2[1];
                let heel = 0.088;
                delta.y = (hip * cos + heel * sin).max(0.125) - hip + 0.001 * t;
                delta.z = hip * sin + heel * (1. - cos);
            }
        }
        _ => {
            if j == 0 {
                delta.y = 0.008 * phase.sin()
            }
        }
    }
    (delta, Quat::from_euler(glam::EulerRot::XYZ, r.x, r.y, r.z))
}

pub(crate) fn actor(arms: bool) -> Vec<u8> {
    let bones = if arms { &ARMS[..] } else { &BODY[..] };
    let mut g = palette(true);
    let mut bind = vec![];
    let mut rest = vec![];
    for (i, &(name, parent, pos)) in bones.iter().enumerate() {
        let p = Vec3::from(pos);
        let local = if i == 0 {
            g.roots.push(i);
            p
        } else {
            let children = &mut g.nodes[parent]["children"];
            if children.is_null() {
                *children = json!([])
            }
            children.as_array_mut().unwrap().push(json!(i));
            p - Vec3::from(bones[parent].2)
        };
        rest.push(local);
        g.nodes.push(json!({"name":name,"translation":local.to_array()}));
        bind.extend(Mat4::from_translation(-p).to_cols_array());
    }
    for (i, &(name, _, _)) in bones.iter().enumerate() {
        if matches!(name, "head" | "hand_l" | "hand_r") {
            let id = g.nodes.len();
            let children = &mut g.nodes[i]["children"];
            if children.is_null() {
                *children = json!([]);
            }
            children.as_array_mut().unwrap().push(json!(id));
            g.nodes.push(json!({"name":format!("socket_{name}")}));
        }
    }
    let inv = g.floats(&bind, 16, "MAT4");
    g.skins.push(
        json!({"name":"rig","joints":(0..bones.len()).collect::<Vec<_>>(),"inverseBindMatrices":inv,"skeleton":0}),
    );
    let clips: &[(&str, f32)] = if arms {
        &[
            ("idle", 0.4),
            ("pistol_idle", 2.),
            ("pistol_fire", 0.2),
            ("pistol_reload", 1.5),
            ("sword_idle", 2.),
            ("sword_swing", 0.6),
            ("use", 0.8),
            ("grenade_idle", 2.),
            ("grenade_hold", 2.),
            ("grenade_throw", 0.5),
            ("cup_idle", 2.),
        ]
    } else {
        &[("idle", 2.), ("walk", 1.), ("run", 0.6), ("talk", 2.), ("react", 0.4), ("death", 1.)]
    };
    for &(name, duration) in clips {
        let n = 32;
        let times: Vec<_> = (0..=n).map(|i| i as f32 / n as f32 * duration).collect();
        let input = g.floats(&times, 1, "SCALAR");
        let mut channels = vec![];
        let mut samplers = vec![];
        for (j, p) in rest.iter().enumerate() {
            let keys: Vec<_> = (0..=n)
                .map(|i| {
                    let f = if arms { arm_motion } else { motion };
                    f(name, i as f32 / n as f32, j)
                })
                .collect();
            let mut track = |path: &str, output: usize| {
                channels.push(json!({"sampler":samplers.len(),"target":{"node":j,"path":path}}));
                samplers.push(json!({"input":input,"output":output}));
            };
            if keys.iter().any(|k| k.0 != Vec3::ZERO) {
                let v: Vec<_> = keys.iter().flat_map(|k| (*p + k.0).to_array()).collect();
                track("translation", g.floats(&v, 3, "VEC3"))
            }
            if keys.iter().any(|k| k.1 != Quat::IDENTITY) {
                let v: Vec<_> = keys.iter().flat_map(|k| k.1.to_array()).collect();
                track("rotation", g.floats(&v, 4, "VEC4"))
            }
        }
        g.animations.push(json!({"name":name,"samplers":samplers,"channels":channels}));
    }
    let mut prims = vec![];
    let mut joints = vec![];
    for (m, mut geo) in costume(arms).into_iter().enumerate() {
        let mut prim = geo.prim(&mut g, m);
        let count = geo.p.len();
        if geo.weights.is_empty() {
            geo.weights = [1., 0., 0., 0.].repeat(count);
        }
        prim["attributes"]["WEIGHTS_0"] = json!(g.floats(&geo.weights, 4, "VEC4"));
        joints.push(json!({"bufferView":g.view(&geo.joints),"componentType":5121,"type":"VEC4","count":count}));
        prims.push(prim);
    }
    let name = if arms { "hands" } else { "person" };
    let mesh = g.mesh(name, prims);
    let extras = if arms { json!({"kind":"hands"}) } else { json!({"kind":"character","skeleton":"humanoid"}) };
    g.node(json!({"mesh":mesh,"name":name,"skin":0,"extras":extras}));
    let mut doc = g.json();
    for (i, a) in joints.into_iter().enumerate() {
        let acc = doc["accessors"].as_array_mut().unwrap();
        let index = acc.len();
        acc.push(a);
        doc["meshes"][0]["primitives"][i]["attributes"]["JOINTS_0"] = json!(index);
    }
    finish(&g, doc)
}

// Test fixtures use placeholder bounds. Publish exact extrema for viewers and animation tools.
pub(crate) fn finish(g: &Glb, mut doc: Value) -> Vec<u8> {
    let bytes = g.bytes_of(&doc);
    let offset = 28 + u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let views = doc["bufferViews"].clone();
    for a in doc["accessors"].as_array_mut().unwrap() {
        if a["min"].is_null() {
            continue;
        }
        let v = &views[a["bufferView"].as_u64().unwrap() as usize];
        let start = offset + v["byteOffset"].as_u64().unwrap() as usize;
        let n = a["min"].as_array().unwrap().len();
        let mut lo = vec![f32::MAX; n];
        let mut hi = vec![f32::MIN; n];
        for (i, b) in
            bytes[start..start + v["byteLength"].as_u64().unwrap() as usize].as_chunks::<4>().0.iter().enumerate()
        {
            let x = f32::from_le_bytes(*b);
            lo[i % n] = lo[i % n].min(x);
            hi[i % n] = hi[i % n].max(x);
        }
        a["min"] = json!(lo);
        a["max"] = json!(hi);
    }
    g.bytes_of(&doc)
}
fn main() {
    fs::create_dir_all("game/assets").unwrap();
    let g = world();
    assert_eq!(g.nodes.iter().filter(|n| n["extras"]["spawn"].is_string()).count(), 34);
    let data = finish(&g, g.json());
    fs::write("game/assets/test_world.glb", data).unwrap();
    for (name, arms) in [("person", false), ("hands", true)] {
        fs::write(format!("game/assets/{name}.glb"), actor(arms)).unwrap();
    }
}
