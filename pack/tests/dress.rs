mod common;
use common::Glb;
use glam::{Mat4, Vec3};
use serde_json::{Value, json};
use std::path::PathBuf;
use story_engine_pack::{Package, Report, bake, build, check, tex};

fn scene(e: Value) -> Glb {
    let mut g = Glb::default();
    g.png("h", 4, 4, &[0, 70, 140, 255].repeat(4).iter().flat_map(|&x| [x, x, x, 255]).collect::<Vec<_>>());
    let mat = g.material("rock", None);
    g.grid("ground", 1, Some(mat));
    g.grid("leaf", 1, None);
    g.node(json!({"name":"other","mesh":1}));
    g.node(json!({"name":"yard","mesh":0,"extras":e}));
    g
}
fn write(g: &Glb) -> PathBuf {
    let path = std::env::temp_dir().join(format!("dress-{}-{:?}.glb", std::process::id(), std::thread::current().id()));
    std::fs::write(&path, g.bytes()).unwrap();
    path
}
fn built(g: &Glb) -> (Package, Report) {
    let (p, r) = build(&write(g), true);
    assert!(r.ok() && r.warnings.is_empty(), "{r}");
    (Package::from_bytes(&p.unwrap().to_bytes()).unwrap(), r)
}
#[test]
fn seam_collision_and_uv2() {
    let mut g = scene(json!({"height_map":"h","subdivisions":2,"collider":"mesh"}));
    let mut prims = vec![];
    for (points, u) in
        [([[0., 0., 0.], [1., 0., 0.], [1., 1., 0.]], 0.), ([[0., 0., 0.], [1., 1., 0.], [0., 1., 0.]], 0.75)]
    {
        let mut p = g.prim(&points, &[[u, 0.]; 3], &[0, 1, 2], Some(0));
        let uv: Vec<_> = points.iter().flat_map(|v| [v[0], v[1]]).collect();
        p["attributes"]["TEXCOORD_1"] = json!(g.floats(&uv, 2, "VEC2"));
        prims.push(p);
    }
    g.meshes[0]["primitives"] = json!(prims);
    let (p, r) = built(&g);
    assert_eq!(r.stats.triangles, 34);
    assert_eq!(p.collider_indices.len(), 96);
    for i in 0..=4 {
        let x = i as f32 * 0.25;
        let seam: Vec<_> = p.meshes[1..]
            .iter()
            .flat_map(|m| p.mesh_vertices(m))
            .map(|v| v.pos)
            .filter(|v| v[0] == x && v[1] == x)
            .collect();
        assert_eq!(p.points.iter().filter(|v| v[0] == x && v[1] == x).count(), 1);
        assert_eq!(seam.len(), 2);
        assert_eq!(seam[0], seam[1]);
        assert_eq!(seam[0][2], 0.05);
    }
    assert!(p.mesh_vertices(&p.meshes[1]).iter().any(|v| v.uv2 == [32768; 2]));
}
#[test]
fn material_normal_bc5_and_shared_mesh_override() {
    let mut g = scene(json!({}));
    g.materials[0]["extras"] = json!({"height_map":"h","displace_mode":"normal"});
    g.node(json!({"mesh":0,"extras":{"height_map":"h","subdivisions":2}}));
    let (p, r) = built(&g);
    assert_eq!(r.stats.triangles, 36);
    let id = p.materials[p.meshes[1].material as usize].normal;
    assert_eq!(p.textures[id as usize].format, 5);
    let pixels = tex::decode_bc(&p.texture_data, 5, 4, 4);
    assert!(pixels[0] > 128 && pixels[4] < 128);
}
#[test]
fn seeded_spacing_turn_slope_and_zone() {
    let mut g = scene(
        json!({"scatter_mesh":"leaf","scatter_density":40,"scatter_seed":22,"scatter_scale_min":0.6,"scatter_scale_max":1.2,"scatter_turn":90,"scatter_align":true,"scatter_spacing":0.18,"zone":"garden"}),
    );
    g.nodes[1]["scale"] = json!([2, 1, 1]);
    let (p, r) = built(&g);
    assert_eq!(p.to_bytes(), built(&g).0.to_bytes());
    assert_eq!(r.stats.triangles, 2 * p.instances.len() as u64);
    assert_eq!(p.meshes.len(), 2);
    assert!((10..82).contains(&p.instances.len()));
    let transforms =
        |p: &Package| p.instances[2..].iter().map(|i| Mat4::from_cols_array(&i.transform)).collect::<Vec<_>>();
    let t = transforms(&p);
    for (j, m) in t.iter().enumerate() {
        assert_eq!(p.name(p.instances[j + 2].zone), "garden");
        assert_eq!(p.instances[j + 2].mesh, 0);
        let up = m.transform_vector3(Vec3::Y);
        assert!((0.6..=1.2).contains(&up.length()) && up.normalize().distance(Vec3::Z) < 1e-5);
        assert!(m.x_axis.x >= 0.);
        assert!(t[..j].iter().all(|a| a.w_axis.distance(m.w_axis) >= 0.18));
    }
    g.nodes[0]["translation"] = json!([12, 3, 0]);
    assert_eq!(t, transforms(&built(&g).0));
    g.nodes[1]["extras"]["scatter_seed"] = json!(23);
    assert_ne!(t, transforms(&built(&g).0));
    g.nodes[1]["extras"]["scatter_slope"] = json!(89);
    assert_eq!(built(&g).0.instances.len(), 2);
}
#[test]
fn bake_keeps_instances_and_displaced_collision() {
    let g = scene(
        json!({"scatter_mesh":"leaf","scatter_density":5,"scatter_slope":180,"height_map":"h","light_static":true,"zone":"garden","collider":"mesh"}),
    );
    let (p, r) = bake::build(&write(&g), bake::Settings::preview(), None);
    let p = p.unwrap_or_else(|| panic!("{r}"));
    assert!(p.instances.len() >= 7);
    assert!(p.points.iter().any(|v| v[2] > 0.));
    assert!(p.instances.iter().any(|i| i.flags == 3 && p.name(i.zone) == "garden"));
    Package::from_bytes(&p.to_bytes()).unwrap();
}
#[test]
fn invalid_extras() {
    for (code, extras) in [
        ("E0717", json!({"height_map":"h","breakable":true})),
        ("E0717", json!({"height_map":"../bad"})),
        ("E0717", json!({"height_map":"h","subdivisions":-1})),
        ("E0718", json!({"scatter_mesh":"leaf","scatter_density":"NaN"})),
        ("E0718", json!({"scatter_mesh":"leaf","scatter_spacing":-1})),
        ("E0718", json!({"scatter_mesh":"leaf","scatter_scale_min":2})),
        ("E0718", json!({"scatter_mesh":"ground"})),
        ("E0718", json!({"scatter_mesh":"leef"})),
    ] {
        let r = check(&write(&scene(extras)));
        assert!(r.errors.iter().any(|x| x.info.code == code && x.subject.contains("yard")), "{r}");
        for s in ["ölçülen", "sınır", "düzelt", "bilgi"] {
            assert!(r.to_string().contains(s))
        }
    }
}
#[test]
fn budgets_before_expansion() {
    for (e, limit, measured) in [
        (json!({"height_map":"h","subdivisions":5}), "subdivisions <= 4", "2048"),
        (json!({"height_map":"h","subdivisions":999999999}), "subdivisions <= 4", "triangles"),
        (json!({"scatter_mesh":"leaf","scatter_density":400}), "scatter_density <= 399", "802"),
        (json!({"scatter_mesh":"leaf","scatter_density":1e200}), "scatter_density <= 399", "triangles"),
    ] {
        let r = check(&write(&scene(e)));
        let err = &r.errors[0];
        assert_eq!(err.info.code, "E0719");
        assert!(err.limit.contains(limit) && err.measured.contains(measured) && err.subject.contains("yard"), "{r}");
    }
    let mut g = scene(json!({"scatter_mesh":"leaf","scatter_density":399}));
    assert_eq!(built(&g).1.stats.triangles, 802);
    let big = g.grid("big", 20, None);
    for _ in 0..124 {
        g.node(json!({"mesh":big}));
    }
    let r = check(&write(&g));
    assert!(r.errors[0].limit.contains("scatter_density <= 398"), "{r}");
    g.nodes[1]["extras"] = json!({"scatter_mesh":"leaf","scatter_density":398});
    assert_eq!(built(&g).1.stats.triangles, 100000);
}
