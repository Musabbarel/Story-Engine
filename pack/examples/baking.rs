//! Procedural test street and CPU preview of the packed lightmaps.
use glam::{Mat4, Vec2, Vec3};
use std::{fs::File, time::Instant};
use story_engine::physics::{Filter, ObjectId, Scene, StaticWorld, Triangle};
use story_engine_pack::{
    Package, Report,
    bake::{self, Kind, Light, Settings},
    source::*,
};
fn node(m: &mut Model, mesh: Option<usize>) -> usize {
    let i = m.nodes.len();
    m.nodes.push(Node {
        name: format!("item{i}"),
        parent: None,
        t: [0.; 3],
        s: [1.; 3],
        r: [0., 0., 0., 1.],
        world: Mat4::IDENTITY,
        mesh,
        skin: None,
        extras: serde_json::json!({"light_static":true}).as_object().unwrap().clone(),
    });
    i
}
fn block(m: &mut Model, center: [f32; 3], size: [f32; 3], material: usize) {
    let mut p = Prim {
        positions: vec![],
        indices: vec![],
        material: Some(material),
        normals: vec![],
        uv0: vec![],
        uv1: vec![],
        joints: vec![],
        weights: vec![],
    };
    for (a, b) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
        for sign in [-1., 1.] {
            let n = a.cross(b) * sign;
            let start = p.positions.len() as u32;
            for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                p.positions.push((Vec3::from(center) + (n + a * x * sign + b * y) * Vec3::from(size) * 0.5).to_array());
                p.normals.push(n.to_array())
            }
            p.indices.extend([0, 1, 2, 0, 2, 3].map(|i| i + start))
        }
    }
    let id = m.meshes.len();
    m.meshes.push(SrcMesh { name: format!("box{id}"), prims: vec![p] });
    node(m, Some(id));
}
fn street() -> Model {
    let mut m = Model::default();
    for (c, e) in [
        ([0.84, 0.9, 1.], [0.; 3]),
        ([0.09, 0.12, 0.18], [0.; 3]),
        ([0.44, 0.37, 0.32], [0.; 3]),
        ([0.05, 0.07, 0.1], [0.; 3]),
        ([0.24, 0.12, 0.05], [1.7, 0.78, 0.22]),
        ([1., 0.7, 0.3], [6., 2.5, 0.45]),
        ([0.26, 0.055, 0.035], [0.; 3]),
        ([0.31, 0.38, 0.45], [0.; 3]),
    ] {
        m.materials.push(Material {
            name: format!("mat{}", m.materials.len()),
            base_color: [c[0], c[1], c[2], 1.],
            emissive: e,
            base_image: None,
            normal_image: None,
            emissive_image: None,
            metallic: 0.,
            roughness: 1.,
            alpha_cutoff: 0.,
            blend: false,
            double_sided: false,
            unlit: false,
            extras: Default::default(),
        })
    }
    block(&mut m, [0., -0.15, 0.], [24., 0.3, 46.], 0);
    block(&mut m, [0., 0.01, 0.], [7., 0.02, 46.], 1);
    for side in [-1., 1.] {
        block(&mut m, [side * 5.2, 0.09, 0.], [3.4, 0.18, 46.], 0);
        block(&mut m, [side * 1.35, 0.025, 0.], [0.55, 0.012, 46.], 7);
        for j in 0..3 {
            let z = (j - 1) as f32 * 14.;
            let height = 9. + ((j + 1) % 3) as f32 * 1.4;
            block(&mut m, [side * 9., height / 2., z], [5., height, 12.8], if j == 1 { 7 } else { 2 });
            block(&mut m, [side * 9., height, z], [5.4, 0.32, 13.1], 0);
            for row in 0..3 {
                for col in 0..5 {
                    let zz = z + (col - 2) as f32 * 2.4;
                    let y = 1.9 + row as f32 * 2.95;
                    let lit = (row * 7 + col * 3 + j + if side > 0. { 1 } else { 0 }) % 5 < 2;
                    block(&mut m, [side * 6.47, y, zz], [0.1, 1.5, 1.22], if lit { 4 } else { 3 });
                    block(&mut m, [side * 6.37, y - 0.77, zz], [0.3, 0.1, 1.45], 0);
                }
            }
        }
        for j in 0..4 {
            let z = (j as f32 - 1.5) * 10. + side * 1.6;
            block(&mut m, [side * 4., 2.35, z], [0.13, 4.4, 0.13], 3);
            block(&mut m, [side * 3.1, 4.52, z], [1.97, 0.12, 0.15], 3);
            block(&mut m, [side * 2.2, 4.36, z], [0.58, 0.21, 0.45], 5);
            let i = node(&mut m, None);
            m.nodes[i].extras.insert("light_size".into(), 0.22.into());
            m.lights.push((
                i,
                Light {
                    position: Vec3::new(side * 2.2, 4.09, z),
                    color: Vec3::new(63., 22., 3.),
                    direction: -Vec3::Y,
                    range: 9.,
                    kind: Kind::Spot { inner: 0.44, outer: 0.98 },
                },
            ));
        }
        for j in 0..2 {
            let z = -11. + j as f32 * 15. + side * 2.;
            let x = side * 2.62;
            block(&mut m, [x, 0.58, z], [1.58, 0.78, 3.95], if j == 0 { 7 } else { 6 });
            block(&mut m, [x, 1.14, z], [1.42, 0.55, 2.18], 3);
            block(&mut m, [x, 1.45, z], [1.51, 0.12, 2.25], 0);
            for a in [-1., 1.] {
                block(&mut m, [x, 0.27, z + a * 1.26], [1.65, 0.48, 0.54], 3)
            }
        }
    }
    m
}
fn picture(p: &Package) {
    let light = bake::lighting(p, 0, 0).unwrap();
    let side = light.map.width as usize;
    let mut tris = vec![];
    let mut surfaces = vec![];
    for m in &p.meshes {
        let v = p.mesh_vertices(m);
        for tri in p.mesh_indices(m).as_chunks::<3>().0 {
            let verts = tri.map(|i| v[i as usize]);
            let [a, b, c] = verts.map(|v| Vec3::from(v.pos));
            tris.push(Triangle::new(a, b, c));
            surfaces.push((
                verts.map(|v| Vec2::new(v.uv2[0] as f32, v.uv2[1] as f32) / 65535.),
                &p.materials[m.material as usize],
            ));
        }
    }
    let world = StaticWorld::build(&tris, &[]);
    let scene = Scene { world: &world, moving: &[] };
    let (width, height) = (427, 240);
    let mut pixels = vec![];
    for y in 0..height {
        for x in 0..width {
            let d = Vec3::new((x as f32 - 213.) / 230., (120. - y as f32) / 230. + 0.085, -1.).normalize();
            let color = if let Some(h) = scene.raycast(Vec3::new(0.4, 1.68, 20.), d, 100., Filter::ALL) {
                let ObjectId::Triangle(i) = h.object else { unreachable!() };
                let [a, b, c] = tris[i as usize].points;
                let ([ta, tb, tc], mat) = surfaces[i as usize];
                let n = (b - a).cross(c - a);
                let q = h.point - a;
                let uv =
                    ta + ((tb - ta) * q.cross(c - a).dot(n) + (tc - ta) * (b - a).cross(q).dot(n)) / n.length_squared();
                let pos = uv * side as f32 - 0.5;
                let f = pos.fract();
                let k = pos.x as usize + side * pos.y as usize;
                let sample = |i| bake::decode(light.map.color[i]);
                let row = |i: usize| sample(i).lerp(sample(i + 1), f.x);
                let c = row(k).lerp(row(k + side), f.y) * glam::Vec4::from(mat.base_color).truncate()
                    + Vec3::from(mat.emissive);
                c.lerp(Vec3::new(0.035, 0.063, 0.135), 1. - (-h.distance * 0.009).exp())
            } else {
                let w = bake::SKY_WIDTH;
                let u = (d.x.atan2(-d.z) / std::f32::consts::TAU + 0.5) * w as f32 - 0.5;
                let v = d.y.max(0.).acos() / std::f32::consts::PI * bake::SKY_HEIGHT as f32 - 0.5;
                let k = u as usize + v as usize * w;
                let at = |j| bake::decode(light.sky[j]);
                let row = |j: usize| at(j).lerp(at(j + 1), u.fract());
                row(k).lerp(row(k + w), v.fract())
            };
            pixels.extend((color / (1. + color)).powf(1. / 2.2).to_array().map(|x| (x * 255.) as u8))
        }
    }
    std::fs::create_dir_all("target/shots").unwrap();
    let mut png = png::Encoder::new(File::create("target/shots/f4a-street.png").unwrap(), width, height);
    png.set_color(png::ColorType::Rgb);
    png.write_header().unwrap().write_image_data(&pixels).unwrap();
}
fn main() {
    for s in [Settings::preview(), Settings::final_quality()] {
        let model = street();
        let now = Instant::now();
        let (p, r) = bake::bake(model, s, None, Report::default());
        assert!(r.ok(), "{r}");
        let p = p.unwrap();
        println!(
            "{s:?} bake {:?} load {:?}",
            now.elapsed(),
            std::fs::read_to_string("/proc/loadavg").unwrap_or_default()
        );
        let bytes = p.to_bytes();
        let now = Instant::now();
        let loaded = Package::from_bytes(&bytes).unwrap();
        println!("{} bytes load {:?}", bytes.len(), now.elapsed());
        picture(&loaded);
    }
}
