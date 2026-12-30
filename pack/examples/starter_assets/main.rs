//! From the workspace root: cargo run -p story-engine-pack --example starter_assets [-- --shots DIR]
#[allow(dead_code)]
#[path = "../test_assets.rs"]
mod shared;
mod verify;
use glam::{Quat, Vec3};
use serde_json::json;
use shared::*;
use std::{fs, path::Path};

type P = [f32; 3];
type Block = (usize, P, P);
const TEAL: usize = 11;
const TILE: usize = 12;
const LEAF: usize = 13;
const LIME: usize = 14;
const GLOW: usize = 15;
const PLASTER: usize = 16;
const TIMBER: usize = 17;

fn decor(g: &mut Glb, name: &str, blocks: &[Block]) -> usize {
    let mesh = parts(g, name, blocks);
    place(g, name, [0.; 3], mesh, json!({"kind":"building","light_static":true}))
}
fn house(g: &mut Glb) {
    for (name, p, s) in [
        ("back_wall", [0., 1.6, -9.], [8.2, 3.2, 0.2]),
        ("west_wall", [-4., 1.6, -6.], [0.2, 3.2, 5.8]),
        ("east_wall", [4., 1.6, -6.], [0.2, 3.2, 5.8]),
        ("door_left", [-2.4, 1.6, -3.], [3.4, 3.2, 0.2]),
        ("door_top", [0., 2.75, -3.], [1.4, 0.9, 0.2]),
        ("pier", [1., 1.6, -3.], [0.6, 3.2, 0.2]),
        ("window_top", [2.25, 2.8, -3.], [1.9, 0.8, 0.2]),
        ("window_base", [2.25, 0.5, -3.], [1.9, 1., 0.2]),
        ("corner", [3.65, 1.6, -3.], [0.9, 3.2, 0.2]),
    ] {
        fixed(g, name, p, s, PLASTER)
    }
    fixed(g, "ceiling", [0., 3.2, -6.], [8.2, 0.12, 6.2], TIMBER);
    decor(g, "floor", &[(WOOD, [0., -0.032, -6.], [7.82, 0.08, 5.82])]);
    let mut beams = vec![
        (TIMBER, [0., 3.1, -2.87], [8.3, 0.21, 0.18]),
        (TIMBER, [0., 2.38, -2.86], [1.87, 0.16, 0.16]),
        (WOOD, [2.25, 0.98, -3.], [2.17, 0.1, 0.5]),
    ];
    for x in [-4., -0.77, 0.77, 4.] {
        beams.push((TIMBER, [x, 1.55, -2.89], [0.15, 3.1, 0.14]))
    }
    for x in [1.27, 3.23] {
        beams.push((TIMBER, [x, 1.7, -3.], [0.09, 1.5, 0.28]))
    }
    beams.push((TIMBER, [2.25, 2.42, -3.], [2.12, 0.1, 0.3]));
    for z in [-4., -6., -8.] {
        beams.push((TIMBER, [0., 3.04, z], [7.84, 0.21, 0.18]))
    }
    decor(g, "trim", &beams);
    for (side, d) in [("west", -1.), ("east", 1.)] {
        let mut roof = vec![(TILE, [0.; 3], [4.96, 0.17, 7.25]), (TIMBER, [0., -0.08, 3.62], [4.96, 0.22, 0.1])];
        for i in -7..=7 {
            roof.push((TILE, [0., 0.09, i as f32 * 0.49], [4.96, 0.08, 0.085]))
        }
        let n = decor(g, &format!("{side}_roof"), &roof);
        g.nodes[n]["translation"] = json!([2.28 * d, 4.07, -6.]);
        g.nodes[n]["rotation"] = json!(Quat::from_rotation_z(-d * 0.411).to_array());
    }
    let mut gable = vec![];
    for (name, z, sign) in [("front_gable", -2.92, 1.), ("back_gable", -9.08, -1.)] {
        let prim = g.prim(
            &[[-4.1 * sign, 3.2, z], [4.1 * sign, 3.2, z], [0., 5.02, z]],
            &[[0., 0.], [1., 0.], [0.5, 1.]],
            &[0, 1, 2],
            Some(PLASTER),
        );
        let mesh = g.mesh(name, vec![prim]);
        place(g, name, [0.; 3], mesh, json!({"light_static":true,"kind":"building"}));
    }
    for x in [-1.2f32, 0., 1.2] {
        let h = 1.8 - x.abs() * 0.44;
        gable.push((TIMBER, [x, 3.2 + h * 0.5, -2.9], [0.14, h, 0.16]))
    }
    decor(g, "gable", &gable);
    decor(
        g,
        "chimney",
        &[(BRICK, [-2.8, 4.3, -7.], [0.77, 2.15, 0.72]), (TIMBER, [-2.8, 5.35, -7.], [0.9, 0.18, 0.86])],
    );
    let mut shutters =
        vec![(TIMBER, [-2.35, 1.7, -2.87], [1.86, 1.54, 0.09]), (TIMBER, [-2.35, 0.95, -2.78], [2.03, 0.12, 0.32])];
    for x in [-2.78, -1.92] {
        shutters.push((TEAL, [x, 1.7, -2.81], [0.82, 1.35, 0.09]));
        for y in [1.24, 2.16] {
            shutters.push((TIMBER, [x, y, -2.74], [0.8, 0.075, 0.08]));
        }
    }
    decor(g, "shutters", &shutters);
    let mut door = vec![(TEAL, [0.69, 1.13, 0.], [1.38, 2.26, 0.08]), (GOLD, [1.24, 1.03, 0.], [0.15, 0.06, 0.15])];
    for x in [0.09, 0.69, 1.29] {
        door.push((TEAL, [x, 1.13, 0.], [0.1, 2.25, 0.11]))
    }
    for y in [0.09, 0.94, 2.17] {
        door.push((TEAL, [0.69, y, 0.], [1.37, 0.13, 0.115]))
    }
    for y in [0.28, 1.98] {
        door.push((GOLD, [0.21, y, 0.065], [0.38, 0.047, 0.017]))
    }
    let mesh = parts(g, "door", &door);
    place(g, "door", [-0.69, 0.02, -3.], mesh, json!({"spawn":"door","kind":"prop"}));
    for (name, m, p, s, kind, t) in [
        ("window", GLASS, [2.25, 1.7, -3.], [1.86, 1.34, 0.045], "glass", 0.5),
        ("crate", WOOD, [-2.9, 0.43, -4.1], [0.84; 3], "wood", 3.5),
    ] {
        let mesh = parts(g, name, &[(m, [0.; 3], s)]);
        place(
            g,
            name,
            p,
            mesh,
            json!({"spawn":name,"kind":"prop","breakable":true,"break_material":kind,"break_anchor":kind=="glass","break_threshold":t,"break_event":format!("{kind}_broken")}),
        );
    }
    // A crate that does not break, to carry about: a game lists it as a prop in `stage.ron`.
    let mesh = parts(g, "crate_01", &[(WOOD, [0.; 3], [0.7; 3])]);
    place(g, "crate_01", [-2.0, 0.36, 3.0], mesh, json!({"spawn":"crate_01","kind":"prop"}));
}
fn room(g: &mut Glb) {
    fixed(g, "table", [2.55, 0.84, -4.3], [2.32, 0.12, 1.7], WOOD);
    for (i, x) in [1.56, 3.54].into_iter().enumerate() {
        fixed(g, &format!("table_leg_{i}"), [x, 0.4, -4.3], [0.13, 0.8, 1.47], TIMBER)
    }
    let mat = item_palette(g);
    for (name, mesh, p) in [
        ("pistol", pistol(g, mat), [2.35, 0.971, -3.88]),
        ("sword", sword(g, mat), [3.1, 0.931, -3.78]),
        ("grenade", grenade(g), [1.86, 0.951, -4.62]),
        ("cup", cup(g, mat), [1.8, 0.971, -3.85]),
    ] {
        // The kit finds what it can hand to the player by `item_<model>`.
        let item = format!("item_{name}");
        let n = place(g, &item, p, mesh, json!({"spawn":item,"kind":"prop"}));
        if name == "pistol" {
            g.nodes[n]["children"] = json!([g.nodes.len()]);
            g.nodes.push(json!({"name":"muzzle","translation":[0.,0.05,-0.185]}))
        }
    }
    fixed(g, "bed", [-3., 0.24, -7.4], [1.5, 0.48, 2.52], WOOD);
    decor(
        g,
        "linen",
        &[
            (WHITE, [-3., 0.54, -7.4], [1.5, 0.15, 2.51]),
            (TEAL, [-3., 0.61, -7.02], [1.53, 0.14, 1.8]),
            (WHITE, [-3., 0.68, -8.24], [1., 0.16, 0.44]),
        ],
    );
    fixed(g, "bookcase", [2.45, 1.04, -8.6], [2.5, 2.08, 0.46], TIMBER);
    let mut books = vec![];
    for j in 0..4 {
        let y = 0.24 + j as f32 * 0.47;
        books.push((WOOD, [2.45, y, -8.32], [2.51, 0.075, 0.38]));
        for i in 0..15 {
            let h = 0.2 + ((i * 7 + j * 3) % 5) as f32 * 0.044;
            books.push((
                if (i + j) % 3 == 0 { TEAL } else { TILE },
                [1.4 + i as f32 * 0.15, y + 0.038 + h / 2., -8.29],
                [0.125, h, 0.2],
            ))
        }
    }
    for (i, m) in [WOOD, TEAL, TILE].into_iter().enumerate() {
        decor(g, &format!("shelf_{i}"), &books.iter().copied().filter(|b| b.0 == m).collect::<Vec<_>>());
    }
    let mut rug = vec![(TILE, [0., 0.013, -6.], [2.32, 0.008, 3.58])];
    for x in [-1., 1.] {
        rug.push((GOLD, [x, 0.019, -6.], [0.045, 0.004, 3.38]))
    }
    for z in [-7.6, -7.48, -4.52, -4.4] {
        rug.push((GOLD, [0., 0.019, z], [2.2, 0.004, 0.045]))
    }
    decor(g, "rug", &rug);
    decor(
        g,
        "picture_frame",
        &[(TIMBER, [-0.52, 1.72, -8.84], [2.08, 1.24, 0.1]), (WHITE, [-0.52, 1.72, -8.78], [1.94, 1.1, 0.03])],
    );
    let mut landscape = vec![(GOLD, [-0.1, 1.98, -8.745], [0.26, 0.26, 0.024])];
    for i in -10i32..=10 {
        let h = 0.2 + 0.076 * (6 - (i + 4).abs()).max(0) as f32 + 0.056 * (5 - (i - 6).abs()).max(0) as f32;
        landscape.push((TEAL, [-0.52 + i as f32 * 0.086, 1.25 + h / 2., -8.73], [0.086, h, 0.029]));
    }
    decor(g, "landscape", &landscape);
    decor(
        g,
        "pendant",
        &[
            (STEEL, [0., 2.8, -6.], [0.04, 0.56, 0.04]),
            (STEEL, [0., 2.58, -6.], [0.53, 0.09, 0.53]),
            (GLOW, [0., 2.46, -6.], [0.28, 0.19, 0.28]),
        ],
    );
}
// Staggered rings give the crowns flat, irregular facets.
fn foliage(g: &mut Glb, name: &str, centres: &[(P, f32)], mat: usize) {
    let mut pos = vec![];
    let mut idx = vec![];
    for &(p, r) in centres {
        let ring = |j: usize, i: usize| {
            let a = (i % 7) as f32 * std::f32::consts::TAU / 7. + j as f32 * 0.4 + p[0];
            let w = [0., 0.91, 1., 0.65, 0.][j];
            Vec3::from(p) + r * Vec3::new(a.cos() * w, [-0.79, -0.4, 0.2, 0.67, 0.89][j], a.sin() * w)
        };
        for j in 0..4 {
            for i in 0..7 {
                let a = ring(j, i);
                let b = ring(j + 1, i);
                let c = ring(j + 1, i + 1);
                let d = ring(j, i + 1);
                for tri in [[a, b, c], [a, c, d]] {
                    if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
                        for v in tri {
                            idx.push(pos.len() as u32);
                            pos.push(v.to_array())
                        }
                    }
                }
            }
        }
    }
    let prim = g.prim(&pos, &vec![[0., 0.]; pos.len()], &idx, Some(mat));
    let mesh = g.mesh(name, vec![prim]);
    place(g, name, [0.; 3], mesh, json!({"kind":"plant","light_static":true}));
}
fn garden(g: &mut Glb) {
    fixed(g, "garden", [0., -0.16, 0.], [25., 0.32, 25.], GRASS);
    for (side, x, z, w, d) in [
        ("north", 0., -12.3, 25., 0.4),
        ("south", 0., 12.3, 25., 0.4),
        ("east", 12.3, 0., 0.4, 24.2),
        ("west", -12.3, 0., 0.4, 24.2),
    ] {
        fixed(g, &format!("{side}_boundary"), [x, 0.82, z], [w, 1.64, d], STONE);
        let mut coping = vec![(TILE, [x, 1.66, z], [w + 0.12, 0.14, d + 0.12])];
        for t in [-10., -5., 0., 5., 10.] {
            coping.push((BRICK, [if x == 0. { t } else { x }, 0.94, if z == 0. { t } else { z }], [0.56, 1.88, 0.56]))
        }
        decor(g, &format!("{side}_posts"), &coping);
    }
    let mut slabs = vec![];
    for i in 0..20 {
        let z = -2.6 + i as f32 * 0.74;
        let mid = if i % 2 == 0 { 0.18 } else { -0.18 };
        slabs.push((PLASTER, [(mid - 1.) / 2., 0., z], [0.96 + mid, 0.022, 0.7]));
        slabs.push((PLASTER, [(mid + 1.) / 2., 0., z], [0.96 - mid, 0.022, 0.7]))
    }
    decor(g, "path", &slabs);
    for (name, x, z) in [("apple", -5., 0.3), ("pear", 6.6, 3.7)] {
        fixed(g, name, [x, 1.5, z], [0.52, 3., 0.52], TIMBER);
        foliage(
            g,
            &format!("{name}_crown"),
            &[([x, 3.6, z], 2.18), ([x - 1.45, 3.25, z + 0.52], 1.37), ([x + 1.48, 3.36, z - 0.28], 1.52)],
            LEAF,
        );
        foliage(
            g,
            &format!("{name}_tips"),
            &[([x - 0.52, 4.54, z + 0.54], 1.55), ([x + 1.21, 4.12, z + 0.88], 1.1)],
            LIME,
        );
    }
    for (name, x, z) in [("left", -3.1, -2.17), ("right", 3., -2.17), ("far", 7., -6.), ("near", -5., 6.)] {
        let mut bushes = vec![];
        let mut flowers = vec![];
        for i in 0..6 {
            let a = x + i as f32 * 0.53 - 1.32;
            let h = 0.39 + 0.08 * (i % 3) as f32;
            bushes.push(([a, h * 0.62, z], h));
            for j in 0..3 {
                flowers.push((
                    if (i + j) % 3 == 0 { GOLD } else { WHITE },
                    [a + 0.18 * (j - 1) as f32, h * 1.52, z + 0.21 * (j % 2) as f32],
                    [0.11, 0.1, 0.11],
                ))
            }
        }
        foliage(g, &format!("{name}_hedge"), &bushes, LEAF);
        decor(g, &format!("{name}_flowers"), &flowers);
    }
    fixed(g, "bench", [-3.7, 0.46, 1.6], [2.42, 0.12, 0.64], WOOD);
    fixed(g, "bench_back", [-3.7, 0.81, 1.31], [2.42, 0.48, 0.09], WOOD);
    for (i, x) in [-4.6, -2.8].into_iter().enumerate() {
        fixed(g, &format!("bench_leg_{i}"), [x, 0.2, 1.6], [0.14, 0.4, 0.6], STEEL)
    }
    fixed(g, "lamp", [2., 1.24, 1.15], [0.14, 2.48, 0.14], STEEL);
    let mut lantern = vec![
        (STEEL, [2., 0.19, 1.15], [0.32, 0.38, 0.32]),
        (STEEL, [2., 2.47, 1.15], [0.5, 0.09, 0.5]),
        (GLOW, [2., 2.78, 1.15], [0.34, 0.55, 0.34]),
        (STEEL, [2., 3.07, 1.15], [0.54, 0.11, 0.54]),
        (STEEL, [2., 3.19, 1.15], [0.28, 0.15, 0.28]),
    ];
    for x in [1.81, 2.19] {
        for z in [0.96, 1.34] {
            lantern.push((STEEL, [x, 2.78, z], [0.04, 0.57, 0.04]))
        }
    }
    decor(g, "lantern", &lantern);
}
fn courtyard() -> Vec<u8> {
    let mut g = palette(false);
    for (name, [red, green, blue]) in [
        ("teal", [0.025, 0.28, 0.26]),
        ("tile", [0.65, 0.13, 0.052]),
        ("leaf", [0.09, 0.29, 0.07]),
        ("lime", [0.34, 0.57, 0.065]),
        ("glow", [1., 0.84, 0.38]),
        ("plaster", [0.94, 0.71, 0.42]),
        ("timber", [0.2, 0.075, 0.035]),
    ] {
        let m = g.material(name, None);
        g.materials[m]["pbrMetallicRoughness"] =
            json!({"baseColorFactor":[red,green,blue,1.],"metallicFactor":0.,"roughnessFactor":1.});
    }
    g.materials[GLOW]["emissiveFactor"] = json!([1., 0.65, 0.21]);
    // Avoid the repeating horizontal bands of the test yard on a long lawn.
    let mut seed = 19u32;
    let mut grass = Vec::new();
    for _ in 0..64 * 64 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let n = (seed >> 28) as u8;
        grass.extend([94 + n, 129 + n, 59 + n, 255]);
    }
    let lawn = g.png("lawn", 64, 64, &grass);
    g.materials[GRASS]["pbrMetallicRoughness"]["baseColorTexture"]["index"] = json!(lawn);
    garden(&mut g);
    house(&mut g);
    room(&mut g);
    for (name, p) in [
        ("player", [0., 0.02, 6.]),
        ("guard", [4., 0., 0.]),
        ("route_01", [4., 0., 4.]),
        ("route_02", [4., 0., 8.]),
        ("route_03", [8., 0., 8.]),
        ("route_04", [8., 0., 0.]),
    ] {
        g.node(json!({"name":name,"translation":p,"extras":{"spawn":name}}));
    }
    for (name, p) in [("room_light", [0., 2.23, -6.]), ("garden_light", [2., 2.77, 1.15])] {
        g.node(json!({"name":name,"translation":p,"extensions":{"KHR_lights_punctual":{"light":0}}}));
    }
    let mut doc = g.json();
    doc["extensionsUsed"] = json!(["KHR_lights_punctual"]);
    doc["extensions"] =
        json!({"KHR_lights_punctual":{"lights":[{"type":"point","color":[1.,0.84,0.63],"intensity":10,"range":6.}]}});
    finish(&g, doc)
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = Path::new("sample/starter");
    fs::create_dir_all(dir)?;
    let mut bytes = 0;
    let mut triangles = 0;
    for (file, data) in [("level.glb", courtyard()), ("hands.glb", actor(true)), ("person.glb", actor(false))] {
        let path = dir.join(file);
        fs::write(&path, &data)?;
        let r = story_engine_pack::check(&path);
        println!("{file} {} bytes {} triangles", data.len(), r.stats.triangles);
        assert_eq!(r.profile.name(), "retro");
        assert!(r.ok() && r.warnings.is_empty(), "{}", r.to_json());
        bytes += data.len();
        triangles += r.stats.triangles;
    }
    assert!(bytes < 3_000_000 && triangles <= 20_000);
    let path = dir.join("level.glb");
    verify::walk(&path)?;
    if let Some(flag) = std::env::args().nth(1) {
        assert_eq!(flag, "--shots");
        verify::shots(&path, Path::new(&std::env::args().nth(2).expect("--shots DIR")))?;
    }
    Ok(())
}
