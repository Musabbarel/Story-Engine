//! See-through surfaces by day and by night: car, boat and a broken window from `game/assets`, smoke between them.
//! Run in the repository: `cargo run --release -p story-engine-pack --example glass`. Writes `target/shots/glass_*.png`.

use std::path::Path;

use glam::{Mat4, Quat, Vec2, Vec3};
use story_engine::particles::{Batches, Instance};
use story_engine::render::scene::build_box_mesh;
use story_engine::render::*;
use story_engine_pack::pack;

const SIZE: (u32, u32) = (1280, 720);

fn load(r: &mut Renderer, draws: &DrawList, name: &str) -> Result<Level, Box<dyn std::error::Error>> {
    let input = format!("game/assets/{name}.glb");
    let output = std::env::temp_dir().join(format!("story-engine-glass-{}-{name}.pak", std::process::id()));
    let report = pack(input.as_ref(), &output, None);
    assert!(report.ok(), "{report}");
    r.load_level(&output)?;
    let camera = Camera::perspective(Vec3::Y, Vec3::ZERO, Vec3::Z, 1.0, 1.0, 0.1, 10.0);
    let level = loop {
        // Levels arrive while frames are drawn.
        r.draw(SIZE, &camera, &Environment::default(), draws, &Layers::default(), &mut Default::default())?;
        if let Some(level) = r.take_level() {
            break level?;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    std::fs::remove_file(output)?;
    Ok(level)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut r = Renderer::headless(SIZE, &RenderConfig::default())?;
    let mut draws = DrawList::with_capacity(512);
    let car = load(&mut r, &draws, "car")?;
    let boat = load(&mut r, &draws, "boat")?;
    let world = load(&mut r, &draws, "test_world")?;

    let mut plain = |base_color| r.create_material(&MaterialDesc { base_color, ..Default::default() });
    let (ground, red, yellow) = (plain([0.3, 0.32, 0.3])?, plain([0.7, 0.08, 0.05])?, plain([0.8, 0.55, 0.05])?);
    // Opacity in code. A smooth surface also shows highlights and the reflection cubemap.
    let bottle = r.create_material(&MaterialDesc {
        base_color: [0.05, 0.4, 0.12],
        opacity: Some(0.5),
        reflective: Some(Reflective { metallic: 0.0, roughness: 0.1 }),
        ..Default::default()
    })?;
    let (v, i) = build_box_mesh(Vec3::ONE, Vec2::ONE);
    let cube = r.create_mesh(&v, &i)?;
    let texels: Vec<u8> = (0..32 * 32)
        .flat_map(|i| {
            let d = Vec2::new((i % 32) as f32 - 15.5, (i / 32) as f32 - 15.5).length() / 16.0;
            [255, 255, 255, ((1.0 - d).clamp(0.0, 1.0) * 255.0) as u8]
        })
        .collect();
    let data = TextureData::Rgba8 { layers: 1, pixels: &texels, generate_mips: true };
    let sprites = r.create_texture_array(&TextureArrayDesc { width: 32, height: 32, data, srgb: true })?;

    // Everything is placed once; a real frame would do this again. The order does not matter.
    draws.clear();
    let block = |material, at: Vec3, size: Vec3| DrawItem {
        casts_shadow: true,
        ..DrawItem::new(cube, material, Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, at))
    };
    draws.push(DrawItem { casts_shadow: false, ..block(ground, Vec3::Y * -0.5, Vec3::new(60.0, 1.0, 60.0)) })?;
    draws.push(block(red, Vec3::new(-2.6, 1.0, -9.0), Vec3::new(0.8, 2.0, 0.8)))?;
    draws.push(block(yellow, Vec3::new(0.3, 0.9, -5.2), Vec3::new(0.7, 1.8, 0.7)))?;
    draws.push(block(bottle, Vec3::new(1.5, 0.4, -2.6), Vec3::new(0.25, 0.8, 0.25)))?;
    for (level, at, turn) in [(&car, Vec3::new(-2.6, 0.75, -5.5), 0.7), (&boat, Vec3::new(3.4, 0.6, -6.5), -0.8)] {
        let place = Mat4::from_rotation_translation(Quat::from_rotation_y(turn), at);
        for item in &level.items {
            draws.push(DrawItem { transform: place * item.transform, casts_shadow: true, ..*item })?;
        }
    }
    // Pieces of the window, drifting apart.
    let p = &world.package;
    let window =
        p.breakables.iter().find(|b| p.name(p.nodes[b.node as usize].name) == "glass_01").expect("in the file");
    for piece in &p.pieces[window.first_piece as usize..][..window.pieces as usize] {
        let center = Vec3::from(piece.center);
        let turn = Quat::from_rotation_y(center.x) * Quat::from_rotation_x(center.y);
        let at = Vec3::new(0.3, 1.1, -3.2) + center * 1.25;
        let place = Mat4::from_rotation_translation(turn, at) * Mat4::from_translation(-center);
        for m in piece.first_mesh..piece.first_mesh + piece.mesh_count {
            let material = world.materials[p.meshes[m as usize].material as usize];
            draws.push(DrawItem::new(world.meshes[m as usize], material, place))?;
        }
    }
    let puffs: Vec<Instance> = (0..24)
        .map(|i| {
            let t = i as f32 / 24.0;
            let position = [-0.6 + t * 1.8, 0.5 + t * 1.3, -4.3 + (i % 5) as f32 * 0.1];
            Instance { position, size: 0.4 + t * 0.5, rotation: t * 9.0, colour: [220, 220, 230, 90], layer: 0 }
        })
        .collect();
    let batches = Batches { alpha: &puffs, additive: &[] };

    let eye = Vec3::new(0.3, 1.65, 0.6);
    let camera = Camera::perspective(eye, Vec3::new(0.2, 1.0, -5.0), Vec3::Y, 1.0, r.aspect(), 0.1, 100.0);
    let day = Environment {
        background: Vec3::new(0.25, 0.38, 0.6),
        ambient_sky: Vec3::new(0.2, 0.24, 0.32),
        ambient_ground: Vec3::new(0.1, 0.09, 0.08),
        sun: Some(Sun { direction: Vec3::new(0.5, 0.8, 0.45), color: Vec3::new(0.75, 0.66, 0.52) }),
        shadow: Some(Shadow::Sun { radius: 9.0, strength: 0.8 }),
        fog: Some(Fog { density: 0.01, falloff: 0.1, height: 0.0 }),
        ..Environment::default()
    };
    let mut night = Environment {
        background: Vec3::new(0.01, 0.014, 0.035),
        ambient_sky: Vec3::new(0.03, 0.035, 0.07),
        ambient_ground: Vec3::splat(0.012),
        sun: None,
        shadow: None,
        fog: Some(Fog { density: 0.03, falloff: 0.1, height: 0.0 }),
        ..day
    };
    let lamp = |position, color| Some(Light { position, range: 9.0, color, spot: None });
    night.lights[0] = lamp(Vec3::new(-0.8, 3.2, -4.0), Vec3::new(9.0, 5.0, 2.0));
    night.lights[1] = lamp(Vec3::new(4.5, 2.6, -4.0), Vec3::new(1.5, 3.0, 6.0));
    std::fs::create_dir_all("target/shots")?;
    for (name, env) in [("day", &day), ("night", &night)] {
        let layers = Layers { particles: Some(ParticleLayer { batches: &batches, sprites }), ..Layers::default() };
        r.draw(SIZE, &camera, env, &draws, &layers, &mut Default::default())?;
        let s = r.stats();
        println!("{name}: {} draws, {} of them see-through, {} rejected", s.draw_calls, s.glass, s.rejected);
        r.save_png(Path::new(&format!("target/shots/glass_{name}.png")))?;
    }
    Ok(())
}
