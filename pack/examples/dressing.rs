//! Offline stone wall and lawn. Same packed triangle / StaticWorld ray path as baking.rs.
#[path = "../tests/common/mod.rs"]
mod common;
use common::Glb;
use glam::{Mat4, Vec3};
use serde_json::json;
use std::{fs, path::Path, time::Instant};
use story_engine::physics::{Filter, ObjectId, Scene, StaticWorld, Triangle};
use story_engine_pack::{Package, pack};

fn scene(dress: bool) -> Glb {
    let mut g = Glb::default();
    let mut pixels = vec![];
    for y in 0..64u32 {
        for x in 0..64u32 {
            let row = y / 16;
            let u = x + 8 * (row % 2);
            let edge = (u % 16).min(16 - u % 16).min(y % 16).min(16 - y % 16);
            let shade =
                if edge == 0 { 0 } else { 130 + ((u / 16 * 37 + row * 71) % 85) + (x * 11 + y * 13) % 32 } as u8;
            pixels.extend([shade, shade, shade, 255]);
        }
    }
    g.png("stone", 64, 64, &pixels);
    for (name, color) in [("stone", [0.61, 0.50, 0.38]), ("soil", [0.13, 0.22, 0.05]), ("grass", [0.31, 0.58, 0.075])] {
        let id = g.material(name, None);
        g.materials[id]["pbrMetallicRoughness"]["baseColorFactor"] = json!([color[0], color[1], color[2], 1]);
    }
    let wall = g.grid("wall", 1, Some(0));
    let lawn = g.grid("lawn", 1, Some(1));
    let mut blades = vec![];
    for i in 0..4 {
        let a = i as f32 * 2.4;
        let d = Vec3::new(a.cos(), 0., a.sin());
        let w = d.cross(Vec3::Y) * 0.016;
        blades.extend(
            [d * 0.022 - w, d * 0.022 + w, d * 0.09 + Vec3::Y * (0.11 + 0.024 * i as f32)].map(|v| v.to_array()),
        );
    }
    let prim = g.prim(&blades, &[[0.; 2]; 12], &(0..12).collect::<Vec<_>>(), Some(2));
    g.mesh("tuft", vec![prim]);
    g.node(json!({"name":"wall","mesh":wall,"translation":[-3,0,0],"scale":[6,2.5,1],"extras":{"kind":"building"}}));
    if dress {
        g.nodes[0]["extras"] = json!({"height_map":"stone","displace_scale":0.17,"subdivisions":5,"kind":"building"});
    }
    let half = std::f32::consts::FRAC_1_SQRT_2;
    for i in 0..12 {
        let x = i % 6 - 3;
        let z = 2 + 2 * (i / 6);
        let node = g.node(json!({"name":format!("yard{i}"),"mesh":lawn,"translation":[x,0,z],"scale":[1,2,1],"rotation":[-half,0,0,half],"extras":{"kind":"plant"}}));
        if dress {
            g.nodes[node]["extras"] = json!({"scatter_mesh":"tuft","scatter_density":95,"scatter_seed":521+i,"scatter_scale_min":0.5,"scatter_scale_max":1.6,"scatter_spacing":0.055,"kind":"plant"});
        }
    }
    g
}

fn picture(p: &Package) {
    let mut tris = vec![];
    let mut colors = vec![];
    for ins in &p.instances {
        let m = &p.meshes[ins.mesh as usize];
        let v = p.mesh_vertices(m);
        let transform = Mat4::from_cols_array(&ins.transform);
        for t in p.mesh_indices(m).as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| transform.transform_point3(v[i as usize].pos.into()));
            tris.push(Triangle::new(a, b, c));
            colors.push(glam::Vec4::from(p.materials[m.material as usize].base_color).truncate());
        }
    }
    let world = StaticWorld::build(&tris, &[]);
    let scene = Scene { world: &world, moving: &[] };
    let (width, height) = (960, 540);
    let mut pixels = vec![];
    let sun = Vec3::new(-0.93, 0.68, 0.31).normalize();
    let camera = Vec3::new(1.75, 1.32, 4.3);
    let forward = Vec3::new(-0.42, -0.21, -1.).normalize();
    let right = forward.cross(Vec3::Y).normalize();
    let up = right.cross(forward);
    for y in 0..height {
        for x in 0..width {
            let mut color = Vec3::ZERO;
            for (sx, sy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let d = (forward + right * ((x as f32 + sx - 480.) / 795.) + up * ((270. - y as f32 - sy) / 795.))
                    .normalize();
                color += if let Some(h) = scene.raycast(camera, d, 100., Filter::ALL) {
                    let ObjectId::Triangle(i) = h.object else { unreachable!() };
                    let [a, b, c] = tris[i as usize].points;
                    let normal = (b - a).cross(c - a).normalize();
                    let shadow = scene.raycast(h.point + sun * 0.001, sun, 12., Filter::ALL).is_some();
                    let diffuse = if shadow { 0. } else { normal.dot(sun).abs() };
                    let ambient = 0.19 + 0.18 * normal.y.max(0.);
                    colors[i as usize]
                        * (Vec3::new(0.75, 0.87, 1.) * ambient + Vec3::new(1., 0.93, 0.73) * diffuse * 2.3)
                } else {
                    Vec3::new(1.1, 1.6, 2.2)
                };
            }
            pixels.extend((color / (4. + color)).powf(1. / 2.2).to_array().map(|x| (x * 255.) as u8));
        }
    }
    let mut png = png::Encoder::new(fs::File::create("target/shots/dressing.png").unwrap(), width, height);
    png.set_color(png::ColorType::Rgb);
    png.write_header().unwrap().write_image_data(&pixels).unwrap();
}

fn main() {
    fs::create_dir_all("target/shots").unwrap();
    let input = Path::new("target/shots/dressing.glb");
    let output = input.with_extension("pak");
    for enabled in [false, true] {
        fs::write(input, scene(enabled).bytes()).unwrap();
        let mut times = vec![];
        for _ in 0..11 {
            let start = Instant::now();
            let r = pack(input, &output, None);
            times.push(start.elapsed());
            assert!(r.ok(), "{r}");
            if times.len() == 11 {
                times.sort();
                println!(
                    "dress {enabled}, median {:?}, {} bytes, {} tris, {} instances, load {}",
                    times[5],
                    r.stats.package_bytes,
                    r.stats.triangles,
                    r.stats.instances,
                    fs::read_to_string("/proc/loadavg").unwrap_or_default()
                );
            }
        }
    }
    picture(&Package::load(&output).unwrap());
}
