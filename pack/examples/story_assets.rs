//! Run from the workspace root with cargo run -p story-engine-pack --example story_assets.
#[path = "../tests/common/mod.rs"]
mod common;
use common::Glb;
use glam::{Quat, Vec3, vec3};
use serde_json::{Value, json};
use std::fs;
type P = [f32; 3];
#[derive(Default)]
struct Geo {
    p: Vec<P>,
    uv: Vec<[f32; 2]>,
    i: Vec<u32>,
}
impl Geo {
    fn face(&mut self, v: [Vec3; 4]) {
        let start = self.p.len() as u32;
        let (u, w) = (v[0].distance(v[1]), v[1].distance(v[2]));
        self.p.extend(v.map(|p| p.to_array()));
        self.uv.extend([[0., w], [u, w], [u, 0.], [0., 0.]]);
        self.i.extend([0, 1, 2, 0, 2, 3].map(|i| start + i));
    }
    fn block(&mut self, at: P, size: P) {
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
                self.face(v);
            }
        }
    }
    fn prim(&self, g: &mut Glb, m: usize) -> Value {
        g.prim(&self.p, &self.uv, &self.i, Some(m))
    }
}
fn finish(g: &Glb, mut doc: Value) -> Vec<u8> {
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
const IRON: usize = 0;
const ICE: usize = 1;
const SNOW: usize = 2;
const STONE: usize = 3;
const WOOD: usize = 4;
const RED: usize = 5;
const LIT: usize = 6;
const DARK: usize = 7;
const GOLD: usize = 8;
const EMBER: usize = 9;
const GREEN: usize = 10;
const GLASS: usize = 11;

fn palette() -> Glb {
    let mut g = Glb::default();
    for (name, rgb) in [
        ("iron", [0.046, 0.073, 0.093]),
        ("ice", [0.29, 0.38, 0.48]),
        ("snow", [0.79, 0.87, 0.94]),
        ("limestone", [0.42, 0.37, 0.33]),
        ("cedar", [0.31, 0.121, 0.053]),
        ("vermilion", [0.74, 0.044, 0.021]),
        ("lantern", [1., 0.51, 0.16]),
        ("midnight", [0.015, 0.025, 0.045]),
        ("ochre", [0.93, 0.52, 0.1]),
        ("ember", [1., 0.12, 0.012]),
        ("pine", [0.025, 0.18, 0.16]),
        ("pane", [0.16, 0.29, 0.37]),
    ] {
        let mut m = json!({"name":name,"pbrMetallicRoughness":{"baseColorFactor":[rgb[0],rgb[1],rgb[2],1.0],"metallicFactor":0}});
        if matches!(name, "lantern" | "ember") {
            m["emissiveFactor"] = json!(rgb);
        }
        if name == "pane" {
            m["alphaMode"] = json!("BLEND");
            m["pbrMetallicRoughness"]["baseColorFactor"][3] = json!(0.64);
        }
        g.materials.push(m);
    }
    g
}
type Block = (usize, P, P);
fn object(g: &mut Glb, name: &str, p: P, b: &[Block], extra: Value) -> usize {
    let mut primitives = vec![];
    for m in 0..g.materials.len() {
        let mut geo = Geo::default();
        for &(mat, at, size) in b {
            if mat == m {
                geo.block(at, size);
            }
        }
        if !geo.p.is_empty() {
            primitives.push(geo.prim(g, m));
        }
    }
    assert!(primitives.len() <= 2, "{name}");
    let mesh = g.mesh(name, primitives);
    g.node(json!({"name":name,"mesh":mesh,"translation":p,"extras":extra}))
}
fn fixed(g: &mut Glb, name: &str, p: P, s: P, m: usize) {
    object(g, name, p, &[(m, [0.; 3], s)], json!({"kind":"building","collider":"box","light_static":true}));
}
fn decor(g: &mut Glb, name: &str, b: &[Block]) {
    object(g, name, [0.; 3], b, json!({"kind":"building","light_static":true}));
}
fn point(g: &mut Glb, name: &str, p: P) {
    g.node(json!({"name":name,"translation":p,"extras":{"spawn":name}}));
}
fn light(g: &mut Glb, name: &str, p: P, cold: bool) {
    g.node(json!({"name":name,"translation":p,"extensions":{"KHR_lights_punctual":{"light":usize::from(cold)}}}));
}
fn level(g: Glb) -> Vec<u8> {
    let mut d = g.json();
    d["extensionsUsed"] = json!(["KHR_lights_punctual"]);
    d["extensions"] = json!({"KHR_lights_punctual":{"lights":[
 {"type":"point","color":[1.,0.54,0.22],"intensity":56,"range":9.0},
 {"type":"point","color":[0.68,0.84,1.],"intensity":110,"range":12.0}]}});
    finish(&g, d)
}
fn lamp(g: &mut Glb, id: &str, x: f32, z: f32, s: f32, cold: bool) {
    let y = if cold { 5.3 } else { 3.75 };
    fixed(g, id, [x, y / 2., z], [0.115, y, 0.115], IRON);
    decor(
        g,
        &format!("{id}_head"),
        &[
            (IRON, [x, 0.29, z], [0.32, 0.58, 0.32]),
            (IRON, [x + s * 0.5, y, z], [1.14, 0.09, 0.1]),
            (IRON, [x + s, y, z], [0.56, 0.15, 0.43]),
            (LIT, [x + s, y - 0.105, z], [0.46, 0.07, 0.36]),
        ],
    );
    light(g, &format!("{id}_light"), [x + s, y - 0.28, z], cold);
}
fn tree(g: &mut Glb, id: &str, x: f32, z: f32) {
    fixed(g, id, [x, 1., z], [0.22, 2., 0.22], WOOD);
    let mut geo = Geo::default();
    let mut branch = |a: Vec3, b: Vec3, w: f32| {
        let start = geo.p.len();
        geo.block([0.; 3], [w, a.distance(b), w]);
        let q = Quat::from_rotation_arc(Vec3::Y, (b - a).normalize());
        for p in &mut geo.p[start..] {
            *p = ((a + b) * 0.5 + q * Vec3::from(*p)).to_array();
        }
    };
    branch(Vec3::Y * 1.9, vec3(0.17, 4.9, 0.), 0.14);
    for i in 0..11 {
        let f = i as f32;
        let d = vec3((f * 2.4).cos(), 0., (f * 2.4).sin());
        let a = vec3(0.06, 1.35 + f * 0.31, 0.);
        let b = a + d * (1.2 - f * 0.07) + Vec3::Y * 0.86;
        branch(a, b, 0.084);
        branch(b, b + d * 0.48 + Vec3::Y * 1.15, 0.043);
        branch(b, b + Vec3::Y * 0.7 - d * 0.26, 0.035);
        branch(b, b + d * 0.81 + Vec3::Y * 0.3, 0.033);
    }
    let p = geo.prim(g, WOOD);
    let mesh = g.mesh(id, vec![p]);
    g.node(json!({"name":format!("{id}_branches"),"mesh":mesh,"translation":[x,0.,z],"extras":{"light_static":true,"kind":"plant"}}));
}
fn courtyard() -> Vec<u8> {
    let mut g = palette();
    let w = &mut g;
    fixed(w, "paving", [0., -0.15, 0.], [26., 0.3, 20.], ICE);
    for s in [-1., 1.] {
        let id = if s < 0. { "home" } else { "opposite" };
        fixed(w, id, [0., 6.5, s * 10.4], [26., 13., 1.], if s < 0. { STONE } else { ICE });
        fixed(w, &format!("{id}_wall"), [s * 12.9, 1.5, 0.], [0.3, 3., 20.], STONE);
        let mut trim =
            vec![(SNOW, [s * 12.9, 3., 0.], [0.42, 0.1, 20.]), (SNOW, [0., 13., s * 9.86], [26., 0.14, 0.52])];
        for i in -4..=4 {
            let x = i as f32 * 2.75;
            trim.push((IRON, [x + 1.28, 6.5, s * 9.85], [0.075, 13., 0.1]));
            for j in 0..4 {
                let y = 1.65 + j as f32 * 3.1;
                if s < 0. && j == 0 && i == 0 {
                    continue;
                }
                let name = format!("{id}_window_{}_{}", i + 4, j);
                let broken = s < 0. && j == 0 && i == 1;
                let m = if (i * 7 + j * 3 + s as i32).rem_euclid(5) < 2 && !broken { LIT } else { DARK };
                decor(
                    w,
                    &name,
                    &[(IRON, [x, y, s * 9.82], [1.72, 1.76, 0.15]), (m, [x, y, s * 9.73], [1.53, 1.56, 0.05])],
                );
                trim.push((SNOW, [x, y - 0.89, s * 9.7], [1.9, 0.09, 0.41]));
                if !broken {
                    trim.push((IRON, [x - 0.23, y, s * 9.68], [0.064, 1.61, 0.08]));
                    trim.push((IRON, [x, y + 0.43, s * 9.68], [1.6, 0.068, 0.08]));
                } else {
                    decor(
                        w,
                        "room",
                        &[
                            (LIT, [x - 0.53, y + 0.3, -9.686], [0.28, 0.36, 0.02]),
                            (WOOD, [x - 0.53, y - 0.1, -9.685], [0.045, 0.49, 0.025]),
                            (WOOD, [x, y - 0.4, -9.68], [1.5, 0.11, 0.025]),
                        ],
                    );
                    object(
                        w,
                        "pane",
                        [x, y, -9.61],
                        &[(GLASS, [0.; 3], [1.52, 1.54, 0.035])],
                        json!({"breakable":true,"break_material":"glass","break_threshold":2.0,"break_pieces":14,"break_event":"shatter","collider":"box"}),
                    );
                }
            }
        }
        for k in -6..=6 {
            trim.push((IRON, [s * 12.68, 1.55, k as f32 * 1.55], [0.15, 3.1, 0.14]));
        }
        decor(w, &format!("{id}_trim"), &trim);
    }
    object(
        w,
        "door_hinge",
        [-0.66, 0., -9.64],
        &[(GREEN, [0.66, 1.16, 0.], [1.32, 2.32, 0.13]), (GOLD, [1.16, 1., 0.11], [0.05, 0.36, 0.08])],
        json!({"spawn":true,"collider":"box"}),
    );
    decor(
        w,
        "porch",
        &[
            (IRON, [0., 2.53, -9.14], [3.1, 0.2, 1.52]),
            (SNOW, [0., 2.66, -9.14], [3.17, 0.08, 1.54]),
            (IRON, [0., 1.2, -9.78], [1.6, 2.4, 0.1]),
        ],
    );
    light(w, "porch_light", [0., 2.25, -8.94], false);
    fixed(w, "bench", [-5., 0.45, 2.], [2.4, 0.12, 0.57], WOOD);
    let mut slats = vec![];
    for s in [-1., 1.] {
        slats.push((IRON, [-5. + s * 0.91, 0.22, 2.], [0.1, 0.44, 0.49]));
        slats.push((IRON, [-5. + s * 0.91, 0.72, 2.25], [0.09, 0.65, 0.08]));
        slats.push((WOOD, [-5., 0.85 + s * 0.099, 2.19], [2.4, 0.16, 0.08]));
        let x = -9. + s * 0.55;
        fixed(w, &format!("bin_{s}"), [x, 0.56, -8.7], [0.9, 1.12, 0.78], GREEN);
        decor(
            w,
            &format!("lid_{s}"),
            &[(IRON, [x, 1.12, -8.7], [1., 0.13, 0.85]), (SNOW, [x, 1.21, -8.7], [0.97, 0.06, 0.8])],
        );
    }
    decor(w, "slats", &slats);
    for (i, (x, z)) in [(-9., -3.), (-7., 6.), (10., 4.), (8., -6.)].into_iter().enumerate() {
        tree(w, &format!("tree{i}"), x, z);
    }
    lamp(w, "bench_lamp", -6.7, 1., 1., false);
    lamp(w, "parking_lamp", 7., 2., -1., true);
    let mut snow = vec![];
    for i in 0..42 {
        let x = ((i * 37 + i * i * 13) % 47) as f32 * 0.49 - 11.2;
        let z = ((i * 23) % 35) as f32 * 0.5 - 8.5;
        snow.push((
            SNOW,
            [x, 0.001 + i as f32 * 0.00015, z],
            [1.4 + (i % 5) as f32 * 0.43, 0.01, 0.47 + (i % 4) as f32 * 0.38],
        ));
    }
    for s in [-1., 1.] {
        snow.push((SNOW, [s * 11.92, 0.035, 0.], [1.6, 0.08, 19.8]));
        snow.push((IRON, [4. + s * 0.76, 0.014, -2.], [0.22, 0.004, 13.]));
        snow.push((SNOW, [4. + s * 1.52, 0.016, 2.], [0.105, 0.006, 5.6]));
    }
    snow.push((SNOW, [4., 0.016, 4.8], [2. * 1.52 + 0.1, 0.006, 0.1]));
    decor(w, "snow_tracks", &snow);
    for (name, p) in [
        ("player", [-5., 0., 1.3]),
        ("path_1", [-3., 0., 0.]),
        ("path_2", [2.5, 0., 2.]),
        ("car", [4., 0., 2.]),
        ("return", [0., 0., -6.]),
        ("throw", [3., 1.6, -4.]),
    ] {
        point(w, name, p);
    }
    level(g)
}
fn checkpoint() -> Vec<u8> {
    let mut g = palette();
    let w = &mut g;
    fixed(w, "road", [0., -0.13, 0.], [12., 0.26, 25.], IRON);
    for s in [-1., 1.] {
        fixed(w, &format!("kerb{s}"), [s * 5.5, 0.07, 0.], [1., 0.14, 25.], ICE);
        fixed(w, &format!("rail{s}"), [s * 5.94, 0.52, 0.], [0.12, 0.76, 25.], STONE);
        let mut fence =
            vec![(IRON, [s * 5.94, 2.52, 0.], [0.08, 0.08, 24.]), (SNOW, [s * 5.94, 0.91, 0.], [0.16, 0.04, 24.])];
        for i in -40..=40 {
            fence.push((IRON, [s * 5.94, 1.71, i as f32 * 0.3], [0.055, 1.62, 0.055]));
        }
        decor(w, &format!("fence{s}"), &fence);
        let x = 4.55 * s;
        fixed(w, &format!("sign{s}"), [x, 1.14, 6.], [0.075, 2.28, 0.075], IRON);
        decor(
            w,
            &format!("mark{s}"),
            &[
                (RED, [x, 2., 6.], [0.94, 0.94, 0.09]),
                (SNOW, [x, 2., 6.06], [0.64, 0.15, 0.04]),
                (SNOW, [x, 2.23, 6.06], [0.23, 0.08, 0.04]),
            ],
        );
    }
    let mut lines = vec![(SNOW, [2.79, 0.006, 2.6], [4.3, 0.012, 0.34])];
    for i in [-2, 2] {
        lines.push((SNOW, [0., 0.006, i as f32 * 5.], [0.107, 0.012, 2.35]));
    }
    decor(w, "stop", &lines);
    // Service opening on +X. The side facing the approaching car is glazed.
    fixed(w, "booth_base", [0.43, 0.47, 0.], [0.14, 0.94, 3.], GREEN);
    for s in [-1., 1.] {
        fixed(w, &format!("panel{s}"), [-0.5, 0.47, s * 1.43], [2., 0.94, 0.14], GREEN);
    }
    fixed(w, "booth_back", [-1.45, 1.84, 0.], [0.1, 1.8, 3.], GREEN);
    fixed(w, "roof", [-0.5, 2.79, 0.], [2.54, 0.23, 3.46], IRON);
    decor(w, "roof_cap", &[(SNOW, [-0.5, 2.94, 0.], [2.52, 0.08, 3.44]), (GOLD, [-0.5, 2.75, 0.], [2.56, 0.08, 3.48])]);
    for s in [-1., 1.] {
        for x in [-1.43, 0.43] {
            fixed(w, &format!("post{x}_{s}"), [x, 1.82, s * 1.43], [0.14, 1.86, 0.14], IRON);
        }
        decor(
            w,
            &format!("glazing{s}"),
            &[(GLASS, [-0.5, 1.8, s * 1.46], [1.74, 1.72, 0.032]), (IRON, [-0.5, 2.28, s * 1.49], [1.8, 0.08, 0.05])],
        );
    }
    decor(
        w,
        "desk",
        &[
            (WOOD, [0.4, 0.974, 0.], [0.64, 0.07, 2.92]),
            (IRON, [0.26, 1.24, -0.93], [0.09, 0.44, 0.58]),
            (IRON, [-0.94, 0.48, 0.], [0.46, 0.09, 0.46]),
            (IRON, [-1.14, 0.74, 0.], [0.065, 0.56, 0.46]),
            (IRON, [-0.94, 0.22, 0.], [0.1, 0.44, 0.1]),
            (IRON, [-0.94, 0.04, 0.], [0.45, 0.08, 0.41]),
        ],
    );
    decor(
        w,
        "interior",
        &[(LIT, [-0.5, 2.64, 0.], [0.42, 0.08, 1.33]), (SNOW, [0.38, 1.02, 0.6], [0.25, 0.016, 0.36])],
    );
    light(w, "desk_light", [-0.2, 2.31, 0.], false);
    fixed(w, "motor", [0.27, 0.59, -2.9], [0.52, 1.18, 0.55], GOLD);
    decor(
        w,
        "signal",
        &[
            (IRON, [-0.12, 1.75, -2.9], [0.34, 0.69, 0.25]),
            (EMBER, [-0.12, 1.89, -2.756], [0.21, 0.21, 0.05]),
            (IRON, [-0.12, 0.73, -2.9], [0.06, 1.46, 0.06]),
        ],
    );
    let mut arm = vec![(SNOW, [2.31, 0., 0.], [4.62, 0.17, 0.14])];
    for i in 0..7 {
        arm.push((RED, [0.31 + 0.67 * i as f32, 0., 0.], [0.29, 0.174, 0.15]));
    }
    object(w, "barrier_hinge", [0.27, 1.18, -2.9], &arm, json!({"spawn":true,"collider":"box"}));
    lamp(w, "flood", 5.42, 2.8, -1., true);
    lamp(w, "exit", -5.42, -5.6, 1., true);
    point(w, "guard", [0.05, 0., 0.]);
    point(w, "driver", [1.44, 1.22, 0.]);
    level(g)
}
fn props() -> Vec<u8> {
    let mut g = palette();
    let mut item = |name: &str, b: &[Block]| {
        let id = object(&mut g, name, [0.; 3], b, json!({"spawn":true}));
        g.nodes[id]["children"] = json!([g.nodes.len()]);
        g.nodes.push(json!({"name":format!("{name}_grip")}));
    };
    item(
        "pack",
        &[
            (SNOW, [0., 0.035, 0.], [0.057, 0.09, 0.025]),
            (RED, [0., 0.061, 0.], [0.058, 0.021, 0.026]),
            (RED, [0., 0.021, 0.013], [0.03, 0.003, 0.002]),
        ],
    );
    item(
        "cigarette",
        &[(SNOW, [0., 0.049, -0.024], [0.008, 0.008, 0.082]), (EMBER, [0., 0.049, -0.067], [0.0083, 0.0083, 0.005])],
    );
    item(
        "matchbox",
        &[
            (WOOD, [0., 0.039, 0.], [0.054, 0.038, 0.018]),
            (GOLD, [0., 0.039, 0.], [0.055, 0.039, 0.014]),
            (GOLD, [0., 0.039, 0.009], [0.032, 0.016, 0.002]),
        ],
    );
    item("match", &[(WOOD, [0., 0.052, 0.], [0.003, 0.048, 0.003]), (RED, [0., 0.077, 0.], [0.005, 0.007, 0.005])]);
    item(
        "passport",
        &[
            (GREEN, [-0.025, 0.047, 0.], [0.09, 0.126, 0.007]),
            (GOLD, [-0.025, 0.082, 0.004], [0.055, 0.005, 0.002]),
            (GOLD, [-0.025, 0.028, 0.004], [0.031, 0.003, 0.002]),
        ],
    );
    let mut pages = vec![
        (GREEN, [-0.069, 0.047, 0.], [0.18, 0.127, 0.006]),
        (GREEN, [-0.124, 0.063, 0.006], [0.032, 0.043, 0.002]),
    ];
    for x in [-0.113, -0.025] {
        pages.push((SNOW, [x, 0.047, 0.004], [0.085, 0.12, 0.002]));
    }
    for i in 0..6 {
        pages.push((GREEN, [-0.025, 0.088 - i as f32 * 0.012, 0.006], [0.059, 0.002, 0.002]));
    }
    item("passport_open", &pages);
    item(
        "key",
        &[
            (IRON, [0., 0.046, 0.], [0.032, 0.035, 0.014]),
            (ICE, [0., 0.083, 0.], [0.01, 0.043, 0.004]),
            (ICE, [0.006, 0.098, 0.], [0.006, 0.006, 0.004]),
            (ICE, [0.006, 0.088, 0.], [0.006, 0.005, 0.004]),
        ],
    );
    // An irregular pebble with a flat underside and a ridge at the top.
    let mut stone = Geo::default();
    for i in 0..7 {
        let edge = |j: usize| {
            let angle = std::f32::consts::TAU * (j % 7) as f32 / 7.;
            vec3(angle.cos() * 0.042, 0.047 + 0.006 * (angle * 3.).sin(), angle.sin() * 0.034)
        };
        let (a, b) = (edge(i), edge(i + 1));
        let top = |v: Vec3| v * 0.61 + vec3(0.006, 0.049, 0.);
        let bottom = |v: Vec3| v * 0.69 + vec3(-0.004, -0.012, 0.);
        stone.face([a, top(a), top(b), b]);
        stone.face([bottom(a), a, b, bottom(b)]);
        for tri in [[top(a), vec3(0., 0.087, 0.), top(b)], [bottom(b), vec3(0., 0.012, 0.), bottom(a)]] {
            let start = stone.p.len() as u32;
            stone.p.extend(tri.map(|v| v.to_array()));
            stone.uv.extend([[0., 0.], [0., 1.], [1., 1.]]);
            stone.i.extend([start, start + 1, start + 2]);
        }
    }
    let primitive = stone.prim(&mut g, STONE);
    let mesh = g.mesh("stone", vec![primitive]);
    let id = g.node(json!({"name":"stone","mesh":mesh,"extras":{"spawn":true}}));
    g.nodes[id]["children"] = json!([g.nodes.len()]);
    g.nodes.push(json!({"name":"stone_grip"}));
    let flame = object(
        &mut g,
        "flame",
        [0., 0.081, 0.],
        &[(EMBER, [0., 0.008, 0.], [0.012, 0.018, 0.011]), (LIT, [0.001, 0.02, 0.], [0.006, 0.013, 0.006])],
        json!({}),
    );
    g.roots.pop();
    let m = g.nodes.iter_mut().find(|n| n["name"] == "match").unwrap();
    m["children"].as_array_mut().unwrap().push(json!(flame));
    finish(&g, g.json())
}
// Preserve the source vertices, weights, hierarchy, sockets and inverse bind matrices.
// Append tracks to the same binary buffer so this follows the current game rigs.
fn actor(hands: bool) -> Vec<u8> {
    let source = if hands { "hands" } else { "person" };
    let bytes = fs::read(format!("game/assets/{source}.glb")).unwrap();
    let end = 20 + u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut d: Value = serde_json::from_slice(&bytes[20..end]).unwrap();
    let mut g = Glb::default();
    g.view(&bytes[end + 8..]);
    let first = d["accessors"].as_array().unwrap().len();
    let clips: &[(&str, f32)] = if hands {
        &[("idle", 2.), ("smoke", 2.8), ("light_match", 1.6), ("hand_over", 1.), ("receive", 1.), ("turn_key", 0.8)]
    } else {
        d["materials"][1]["pbrMetallicRoughness"]["baseColorFactor"] = json!([0.48, 0.56, 0.76, 1.]);
        &[("idle", 2.), ("reach_out", 0.75), ("take", 0.85), ("inspect", 2.2), ("give_back", 1.), ("wave_through", 1.6)]
    };
    for &(name, duration) in clips {
        let times: Vec<_> = (0..=32).map(|i| i as f32 / 32. * duration).collect();
        let input = first + g.floats(&times, 1, "SCALAR");
        let mut channels = vec![];
        let mut samplers = vec![];
        for (j, node) in d["nodes"].as_array().unwrap().iter().enumerate() {
            let bone = node["name"].as_str().unwrap_or("");
            let keys: Vec<_> = (0..=32).map(|i| pose(hands, name, bone, i as f32 / 32.)).collect();
            let mut track = |path: &str, a: usize| {
                channels.push(json!({"sampler":samplers.len(),"target":{"node":j,"path":path}}));
                samplers.push(json!({"input":input,"output":first+a}));
            };
            if keys.iter().any(|k| k.0 != Vec3::ZERO) {
                let p = Vec3::from_array(serde_json::from_value(node["translation"].clone()).unwrap());
                let v: Vec<_> = keys.iter().flat_map(|k| (p + k.0).to_array()).collect();
                track("translation", g.floats(&v, 3, "VEC3"));
            }
            if keys.iter().any(|k| k.1 != Quat::IDENTITY) {
                let v: Vec<_> = keys.iter().flat_map(|k| k.1.to_array()).collect();
                track("rotation", g.floats(&v, 4, "VEC4"));
            }
        }
        g.animations.push(json!({"name":name,"samplers":samplers,"channels":channels}));
    }
    let mut new = g.json();
    d["animations"] = new["animations"].take();
    d["buffers"] = new["buffers"].take();
    let base = d["bufferViews"].as_array().unwrap().len() - 1;
    for a in new["accessors"].as_array_mut().unwrap() {
        a["bufferView"] = json!(base + a["bufferView"].as_u64().unwrap() as usize);
        d["accessors"].as_array_mut().unwrap().push(a.take());
    }
    d["bufferViews"].as_array_mut().unwrap().extend(new["bufferViews"].as_array().unwrap().iter().skip(1).cloned());
    finish(&g, d)
}
fn pose(hands: bool, name: &str, bone: &str, t: f32) -> (Vec3, Quat) {
    let f = t * t * (3. - 2. * t);
    let pulse = (t * std::f32::consts::PI).sin().powi(2);
    let breath = 0.018 * (t * std::f32::consts::TAU).sin();
    if !hands {
        let (raise, bend, look, swing) = match name {
            "reach_out" => (1.33 * f, 0.31 * f, 0.13 * f, 0.),
            "take" => (1.33 - 0.96 * f, 0.31 + 1.71 * f, 0.13 + 0.4 * f, 0.),
            "inspect" => (0.37, 2.02 + breath, 0.53 + 0.09 * pulse, 0.),
            "give_back" => (0.37 + 0.96 * f, 2.02 - 1.71 * f, 0.53 - 0.4 * f, 0.),
            "wave_through" => {
                (1.33 * (1. - f) + 0.54 * pulse, 0.31 * (1. - f) + 0.92 * pulse, 0.13 * (1. - f), 1.2 * pulse)
            }
            _ => (0., 0., 0., 0.),
        };
        let q = match bone {
            "chest" => Quat::from_rotation_x(breath),
            "head" => Quat::from_rotation_x(-look) * Quat::from_rotation_y(breath * 4.),
            "upper_arm_r" => Quat::from_rotation_y(-swing) * Quat::from_rotation_x(raise),
            "lower_arm_r" => Quat::from_rotation_x(bend),
            "hand_r" => Quat::from_rotation_y(-0.65 * look),
            _ => Quat::IDENTITY,
        };
        return (Vec3::ZERO, q);
    }
    let right = bone.ends_with("_r");
    let s = if right { 1. } else { -1. };
    let mut delta = vec3(0., breath * 0.16, 0.);
    let mut roll = 0.;
    match name {
        "smoke" if right => delta += vec3(-0.125, 0.078, 0.29) * pulse,
        "light_match" => {
            // Bring the head to the striker, swipe forward, then lift the flame.
            let strike = ((t - 0.45) * 10.).clamp(0., 1.);
            delta += vec3(-s * 0.102, if right { 0.05 } else { 0.047 }, 0.04) * pulse;
            if right {
                let lift = ((t - 0.52) / 0.14).clamp(0., 1.);
                roll = 1.08 * pulse * (1. - lift);
                delta.y += 0.065 * lift * pulse;
                delta.z += (0.026 - 0.052 * strike) * pulse;
            }
        }
        "hand_over" | "receive" if right => {
            let a = if name == "receive" { 1. - f } else { f };
            delta += vec3(-0.1, 0.08, -0.16) * a;
        }
        "turn_key" if right => {
            delta += vec3(0.03, -0.025, -0.11) * pulse;
            roll = -1.24 * pulse;
        }
        _ => {}
    }
    let r = Quat::from_rotation_z(roll);
    let shoulder = vec3(0.255 * s, -0.31, 0.06);
    let elbow = vec3(0.309 * s, -0.145, -0.236);
    let grip = vec3(0.15 * s, -0.15, -0.42);
    let wrist = vec3(0.029 * s, 0., 0.055);
    let bend = elbow + delta * 0.48;
    let upper = Quat::from_rotation_arc((elbow - shoulder).normalize(), (bend - shoulder).normalize());
    let lower =
        Quat::from_rotation_arc((grip + wrist - elbow).normalize(), (grip + delta + r * wrist - bend).normalize());
    match bone {
        "upper_arm_l" | "upper_arm_r" => (Vec3::ZERO, upper),
        "lower_arm_l" | "lower_arm_r" => {
            (upper.inverse() * (bend - shoulder) - (elbow - shoulder), upper.inverse() * lower)
        }
        "hand_l" | "hand_r" => (lower.inverse() * (grip + delta - bend) - (grip - elbow), lower.inverse() * r),
        _ => (Vec3::ZERO, Quat::IDENTITY),
    }
}
fn main() {
    fs::create_dir_all("sample/assets").unwrap();
    for (name, data) in [
        ("courtyard", courtyard()),
        ("checkpoint", checkpoint()),
        ("props", props()),
        ("guard", actor(false)),
        ("hands", actor(true)),
    ] {
        fs::write(format!("sample/assets/{name}.glb"), data).unwrap();
    }
}
