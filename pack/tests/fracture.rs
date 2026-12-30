mod common;
use common::{Glb, Rng, prism};
use glam::DVec3;
use serde_json::json;
use std::collections::BTreeSet;
use story_engine_pack::{Package, build, fracture::unsupported};

fn scene(name: &str, kind: &str, p: &[[f32; 3]], idx: &[u32], count: Option<usize>) -> Glb {
    let mut g = Glb::default();
    let prim = g.prim(p, &p.iter().map(|q| [q[0], q[1]]).collect::<Vec<_>>(), idx, None);
    let mesh = g.mesh("mesh", vec![prim]);
    let mut extras = json!({"breakable":true,"break_material":kind,"break_anchor":true});
    if let Some(n) = count {
        extras["break_pieces"] = json!(n)
    }
    g.node(json!({"name":name,"mesh":mesh,"extras":extras}));
    g
}
fn run(g: &Glb) -> Result<Package, String> {
    let path =
        std::env::temp_dir().join(format!("fracture-{}-{:?}.glb", std::process::id(), std::thread::current().id()));
    std::fs::write(&path, g.bytes()).unwrap();
    let (p, r) = build(&path, true);
    std::fs::remove_file(path).unwrap();
    p.ok_or_else(|| r.to_string())
}
fn check(name: &str, kind: &str, ring: &[[f32; 2]], depth: f32, count: Option<usize>) -> Package {
    let (p, idx) = prism(ring, depth);
    let g = scene(name, kind, &p, &idx, count);
    let pkg = run(&g).unwrap_or_else(|e| panic!("{name}: {e}"));
    let original = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| f64::from(a[0]) * f64::from(b[1]) - f64::from(a[1]) * f64::from(b[0]))
        .sum::<f64>()
        * 0.5
        * f64::from(depth);
    let mut sum = 0.;
    assert_eq!(pkg, Package::from_bytes(&pkg.to_bytes()).unwrap());
    let b = pkg.breakables[0];
    assert_ne!(b.anchor, 0);
    assert_eq!(
        pkg.pieces.len(),
        count.unwrap_or(match kind {
            "wood" => 12,
            "ceramic" => 16,
            _ => 24,
        })
    );
    for (i, r) in pkg.pieces.iter().enumerate() {
        let mut edges = BTreeSet::new();
        let mut vol = 0.;
        for m in &pkg.meshes[r.first_mesh as usize..][..r.mesh_count as usize] {
            let verts = pkg.mesh_vertices(m);
            for tri in pkg.mesh_indices(m).as_chunks::<3>().0 {
                let points = tri.map(|k| DVec3::from(verts[k as usize].pos.map(f64::from)));
                let [a, b, c] = points;
                vol += a.dot(b.cross(c)) / 6.;
                assert_ne!((b - a).cross(c - a), DVec3::ZERO);
                for j in 0..3 {
                    let key = |k: usize| points[k].to_array().map(|x| if x == 0. { 0 } else { x.to_bits() });
                    assert!(edges.insert((key(j), key((j + 1) % 3))));
                }
            }
        }
        assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))));
        assert!(vol > 0. && (vol / f64::from(r.volume) - 1.).abs() < 1e-5);
        for (j, q) in pkg.pieces.iter().enumerate() {
            assert_eq!(r.neighbours >> j & 1, q.neighbours >> i & 1)
        }
        sum += vol;
    }
    let err = (sum / original - 1.).abs();
    println!("{name} error {:.9}%", err * 100.);
    assert!(err < 0.0001);
    pkg
}
const BOX: [[f32; 2]; 4] = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];
fn radial(n: usize, mut radius: impl FnMut() -> f32) -> Vec<[f32; 2]> {
    (0..n)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / n as f32;
            let r = radius();
            [r * a.cos(), r * a.sin()]
        })
        .collect()
}
#[test]
fn solids() {
    let p = check("box", "wood", &BOX, 2., None);
    assert_eq!(p.to_bytes(), check("box", "wood", &BOX, 2., None).to_bytes());
    check("plate", "glass", &BOX, 0.012, None);
    check("L", "brick", &[[-1., -1.], [2., -1.], [2., 0.3], [0.3, 0.3], [0.3, 2.], [-1., 2.]], 1., None);
    check("cylinder", "concrete", &radial(32, || 1.), 1., None);
    let mut rng = Rng(12345);
    check("noisy", "ceramic", &radial(29, || 0.5 + rng.below(500) as f32 / 1000.), 1., None);
    let tiny = check("tiny", "wood", &BOX.map(|p| p.map(|x| x * 0.005)), 0.005, Some(2));
    assert!(tiny.pieces.iter().all(|p| p.particle_only == 1));
}
#[test]
fn random_solids() {
    let mut rng = Rng(0xcafe);
    for i in 0..200 {
        let ring = radial(5 + rng.below(10), || 0.4 + rng.below(600) as f32 / 1000.);
        check(
            &format!("seed{i}"),
            ["wood", "glass", "ceramic", "brick", "concrete"][i % 5],
            &ring,
            0.05 + rng.below(200) as f32 / 100.,
            Some(2 + rng.below(31)),
        );
    }
}
#[test]
fn invalid_solids() {
    let (p, idx) = prism(&BOX, 1.);
    let reject = |p: &[_], idx: &[_], msg: &str| {
        let e = run(&scene("broken", "brick", p, idx, None)).unwrap_err();
        assert!(e.contains("E0800") && e.contains("broken") && e.contains(msg), "{e}");
    };
    reject(&p, &idx[3..], "open edges");
    let mut bad = idx.clone();
    bad[0] = bad[1];
    reject(&p, &bad, "degenerate");
    let mut both = p.clone();
    both.extend(p.iter().map(|&[x, y, z]| [x + 0.2, y + 0.3, z + 0.1]));
    let mut ids = idx.clone();
    ids.extend(idx.iter().map(|&i| i + p.len() as u32));
    reject(&both, &ids, "intersection");
}
#[test]
fn random_graphs() {
    let mut rng = Rng(123);
    for n in 0..=32 {
        for _ in 0..100 {
            let mut edges = vec![0u32; n];
            for i in 0..n {
                for j in 0..i {
                    if rng.below(7) == 0 {
                        edges[i] |= 1 << j;
                        edges[j] |= 1 << i
                    }
                }
            }
            let broken = rng.next() as u32;
            let anchors = rng.next() as u32;
            let mut expected = 0;
            for i in 0..n {
                if broken >> i & 1 != 0 {
                    continue;
                }
                let mut seen = vec![false; n];
                let mut work = vec![i];
                while let Some(k) = work.pop() {
                    if seen[k] {
                        continue;
                    }
                    seen[k] = true;
                    for j in 0..n {
                        if (edges[k] & !broken) >> j & 1 != 0 {
                            work.push(j)
                        }
                    }
                }
                if !(0..n).any(|j| seen[j] && anchors >> j & 1 != 0) {
                    expected |= 1 << i
                }
            }
            assert_eq!(unsupported(&edges, anchors, broken), expected);
        }
    }
}

#[test]
fn hollow_and_corrupt_records() {
    let (mut p, mut idx) = prism(&BOX, 2.);
    let n = p.len() as u32;
    p.extend(p.clone().iter().map(|v| v.map(|x| x * 0.6)));
    for &[a, b, c] in idx.clone().as_chunks::<3>().0 {
        idx.extend([a + n, c + n, b + n]);
    }
    let mut g = scene("shell", "wood", &p, &idx, Some(2));
    g.node(json!({"name":"pin","translation":[0.,-1.,0.],"scale":[0.05,0.05,0.05]}));
    g.nodes[0]["extras"]["break_anchor"] = json!("pin");
    let pkg = run(&g).unwrap();
    let v = pkg.pieces.iter().map(|p| p.volume).sum::<f32>();
    assert!((v - (8. - 1.2f32.powi(3))).abs() < 1e-5);
    assert_ne!(pkg.breakables[0].anchor, 0);
    assert_eq!(pkg.pieces[0].neighbours, 2);
    let corrupt = |edit: fn(&mut Package)| {
        let mut copy = pkg.clone();
        edit(&mut copy);
        assert_eq!(Package::from_bytes(&copy.to_bytes()).unwrap_err().info.code, "E0711");
    };
    corrupt(|p| p.pieces[0].neighbours = 0);
    corrupt(|p| p.pieces[0].first_mesh = u32::MAX);
    corrupt(|p| p.pieces[0].first_hull = u32::MAX);
    corrupt(|p| p.pieces[0].hull_count = 33);
    corrupt(|p| p.pieces[0].inertia[0] = 0.);
    corrupt(|p| p.hulls[0][0] = f32::NAN);
    corrupt(|p| p.breakables[0].anchor = 4);
    corrupt(|p| p.breakables[0].first_piece = u32::MAX);
}

#[test]
fn welded_box_preserves_uvs_mass_and_inertia() {
    use glam::{Mat3, Vec3};
    let mut g = Glb::default();
    let mesh = common::box_mesh(&mut g, [1.; 3], None);
    g.node(json!({"name":"density","mesh":mesh,"scale":[2.,3.,4.],"extras":{"breakable":true,"break_material":"concrete","break_pieces":32}}));
    let pkg = run(&g).unwrap();
    let b = pkg.breakables[0];
    let mut total = 0.;
    let mut moment = Vec3::ZERO;
    let mut inertia = Mat3::ZERO;
    for p in &pkg.pieces {
        let c = Vec3::from(p.center);
        total += p.mass;
        moment += p.mass * c;
        inertia += Mat3::from_cols_array(&p.inertia)
            + (Mat3::IDENTITY * c.length_squared() - Mat3::from_cols(c * c.x, c * c.y, c * c.z)) * p.mass;
        for m in &pkg.meshes[p.first_mesh as usize..][..p.mesh_count as usize] {
            let verts = pkg.mesh_vertices(m);
            let uv = |i: u32| glam::Vec2::from(verts[i as usize].uv.map(story_engine_pack::geom::half));
            for &[a, b0, c] in pkg.mesh_indices(m).as_chunks::<3>().0 {
                if m.material == b.inside {
                    for i in [b0, c] {
                        let distance = Vec3::from(verts[a as usize].pos).distance(Vec3::from(verts[i as usize].pos));
                        assert!((uv(a).distance(uv(i)) - distance).abs() < 0.004);
                    }
                } else {
                    for i in [a, b0, c] {
                        let v = verts[i as usize];
                        let axis = v.normal[..3].iter().position(|n| n.abs() == 127).unwrap();
                        let sign = v.normal[axis].signum() as f32;
                        let point = Vec3::from(v.pos) / Vec3::new(2., 3., 4.);
                        let expected = glam::Vec2::new(0.5 + sign * point[(axis + 1) % 3], 0.5 - point[(axis + 2) % 3]);
                        assert!(uv(i).distance(expected) < 0.001);
                    }
                }
            }
        }
    }
    assert!((total - 24. * 2400.).abs() < 0.05);
    assert!(moment.length() < 0.02);
    let expected = Mat3::from_diagonal(Vec3::new(25., 20., 13.) * (24. * 2400. / 12.));
    assert!(inertia.abs_diff_eq(expected, 0.1));
}

#[test]
fn see_through_objects_break_into_see_through_pieces() {
    let (p, idx) = prism(&[[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]], 0.03);
    let mut g = scene("pane", "glass", &p, &idx, Some(6));
    let pane = g.material("pane", None);
    g.materials[pane]["alphaMode"] = json!("BLEND");
    g.materials[pane]["pbrMetallicRoughness"] = json!({"baseColorFactor": [0.3, 0.7, 0.8, 0.25]});
    g.meshes[0]["primitives"][0]["material"] = json!(pane);
    let pkg = run(&g).unwrap();
    for m in &pkg.meshes {
        let material = pkg.materials[m.material as usize];
        // Cut faces are twice as dense, so standing edges read.
        let alpha = if material.name == pkg.materials.last().unwrap().name { 0.5 } else { 0.25 };
        assert_eq!((material.flags & 8, material.base_color[3], material.alpha_cutoff), (8, alpha, 0.));
    }
    assert_eq!(pkg.materials.len(), g.materials.len() + 1, "one for the cuts");
}
