//! Export exploded fracture meshes. Run from the workspace root.
#[path = "../tests/common/mod.rs"]
mod common;
use common::{Glb, box_mesh};
use glam::{Mat4, Vec3};
use serde_json::json;
use std::{fs, path::Path};
use story_engine::{
    core::measure::Scopes,
    render::{
        Camera, DrawItem, DrawList, Environment, Layers, MaterialDesc, RenderConfig, Renderer, Texture,
        TextureArrayDesc, TextureData,
    },
};
use story_engine_pack::{Package, build};

// Decorative albedo only for the example. Both exports use the same projections.
fn pattern(kind: u32) -> Option<Vec<u8>> {
    if !matches!(kind, 2 | 4) {
        return None;
    }
    let mut pixels = Vec::new();
    for y in 0_i32..128 {
        for x in 0_i32..128 {
            let c = if kind == 4 {
                let col = (x + 16 * (y / 16 % 2)) % 128;
                if y % 16 < 2 || col % 32 < 2 {
                    [145, 134, 122]
                } else {
                    let v = ((col / 32 * 17 + y / 16 * 31) % 37) as u8;
                    [158 + v, 68 + v / 2, 45 + v / 2]
                }
            } else {
                let edge = x.min(127 - x).min(y.min(127 - y));
                let rail = (x - y).abs();
                if edge < 2 || edge == 11 || rail == 8 {
                    [77, 44, 23]
                } else if edge < 11 || rail < 8 {
                    [204, 144, 82]
                } else if x % 16 < 2 {
                    [100, 56, 27]
                } else {
                    let v = ((x / 16 * 19 + x * 7 + y / 24) % 32) as u8;
                    [143 + v, 81 + v, 39 + v]
                }
            };
            pixels.extend([c[0], c[1], c[2], 255]);
        }
    }
    Some(pixels)
}

fn exploded(pkg: &Package) -> Glb {
    let mut g = Glb::default();
    for m in &pkg.materials {
        let texture = if pkg.name(m.name).ends_with(":inside") {
            None
        } else {
            pattern(pkg.breakables[0].material).map(|data| g.png("surface", 128, 128, &data))
        };
        let i = g.material(pkg.name(m.name), texture);
        g.materials[i]["pbrMetallicRoughness"]["baseColorFactor"] = json!(m.base_color);
    }
    for (i, p) in pkg.pieces.iter().enumerate() {
        let mut prims = Vec::new();
        for m in &pkg.meshes[p.first_mesh as usize..][..p.mesh_count as usize] {
            let v = pkg.mesh_vertices(m);
            let uv: Vec<_> = v.iter().map(|v| v.uv.map(story_engine_pack::geom::half)).collect();
            let pos: Vec<_> = v
                .iter()
                .map(|v| {
                    (Vec3::from(v.pos)
                        + Vec3::from(p.center) * if pkg.breakables[0].material == 2 { 0.59 } else { 0.32 })
                    .to_array()
                })
                .collect();

            prims.push(g.prim(&pos, &uv, &pkg.mesh_indices(m), Some(m.material as usize)));
        }
        let mesh = g.mesh(&format!("piece{i}"), prims);
        g.node(json!({"name":format!("piece{i}"),"mesh":mesh}));
    }
    g
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = Path::new("target/shots");
    fs::create_dir_all(dir)?;
    let mut examples = Vec::new();
    for (name, kind, size, color) in [
        ("plate", "glass", [1.7, 1.7, 0.035], [0.12, 0.49, 0.72]),
        ("crate", "wood", [1.35, 1.45, 1.35], [1.; 3]),
        ("wall", "brick", [1.9, 1.6, 0.28], [1.; 3]),
        ("block", "concrete", [1.5; 3], [0.4; 3]),
        ("tile", "ceramic", [1.5, 1.5, 0.2], [0.9; 3]),
    ] {
        let mut g = Glb::default();
        let m = g.material(name, None);
        g.materials[m]["pbrMetallicRoughness"]["baseColorFactor"] = json!([color[0], color[1], color[2], 1.]);
        let mesh = box_mesh(&mut g, size, Some(m));
        g.node(json!({"name":name,"mesh":mesh,"extras":{"breakable":true,"break_material":kind}}));
        let path = dir.join(format!("{name}-source.glb"));
        fs::write(&path, g.bytes())?;
        let (p, r) = build(&path, true);
        let p = p.ok_or_else(|| r.to_string())?;
        let mut times = Vec::new();
        for _ in 0..21 {
            let (obj, r) = build(&path, true);
            times.push(r.stats.fracture_time);
            assert!(obj.is_some(), "{r}");
        }
        times.sort();
        println!("{kind} {:?}, median fracture {:?}", r.stats.fractures, times[10]);
        fs::remove_file(path)?;
        if examples.len() < 3 {
            fs::write(dir.join(format!("{name}.glb")), exploded(&p).bytes())?;
            examples.push(p);
        }
    }
    render(dir, &examples)
}

fn render(dir: &Path, examples: &[Package]) -> Result<(), Box<dyn std::error::Error>> {
    let size = (1500, 600);
    let mut renderer = Renderer::headless(size, &RenderConfig { internal_size: size, ..RenderConfig::default() })?;
    let mut draws = DrawList::with_capacity(256);
    for (j, pkg) in examples.iter().enumerate() {
        let mut materials = Vec::new();
        for m in &pkg.materials {
            let texture = if pkg.name(m.name).ends_with(":inside") {
                None
            } else if let Some(data) = pattern(pkg.breakables[0].material) {
                let array = renderer.create_texture_array(&TextureArrayDesc {
                    width: 128,
                    height: 128,
                    srgb: true,
                    data: TextureData::Rgba8 { layers: 1, pixels: &data, generate_mips: true },
                })?;
                Some(Texture { array, layer: 0 })
            } else {
                None
            };
            materials.push(renderer.create_material(&MaterialDesc {
                texture,
                base_color: [m.base_color[0], m.base_color[1], m.base_color[2]],
                ..MaterialDesc::default()
            })?);
        }
        for p in &pkg.pieces {
            let transform = Mat4::from_translation(Vec3::X * (j as f32 - 1.) * 2.8)
                * Mat4::from_rotation_y([-0.13, -0.25, 0.15][j])
                * Mat4::from_translation(
                    Vec3::from(p.center) * if pkg.breakables[0].material == 2 { 0.59 } else { 0.32 },
                );
            for m in &pkg.meshes[p.first_mesh as usize..][..p.mesh_count as usize] {
                let mesh = renderer.create_mesh(&pkg.mesh_vertices(m), &pkg.mesh_indices(m))?;
                draws.push(DrawItem::new(mesh, materials[m.material as usize], transform))?;
            }
        }
    }
    let camera = Camera::perspective(
        Vec3::new(0., 1.6, 9.),
        Vec3::ZERO,
        Vec3::Y,
        24f32.to_radians(),
        renderer.aspect(),
        0.1,
        100.,
    );
    let mut scopes = Scopes::default();
    let env = Environment::default();
    for _ in 0..3 {
        renderer.draw(size, &camera, &env, &draws, &Layers::default(), &mut scopes)?;
    }
    renderer.save_png(&dir.join("fracture.png"))?;
    Ok(())
}
