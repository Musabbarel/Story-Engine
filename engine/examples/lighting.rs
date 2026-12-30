//! Lighting and materials: baked light, a lamp with a live shadow, fog, sky, a custom shader.
//! Run: cargo run -p story-engine --example lighting
use std::path::Path;

use glam::{Mat4, UVec3, Vec2, Vec3};
use story_engine::core::error::EngineError;
use story_engine::core::measure::Scopes;
use story_engine::render::*;

const SIZE: (u32, u32) = (1280, 720);

fn main() -> Result<(), EngineError> {
    // Compile time of the game: `story-engine shader puddle.glsl --out puddle.spv`, or this call in a build step.
    let source = std::env::temp_dir().join("puddle.glsl");
    std::fs::write(
        &source,
        "// params: 0 = ripples per meter\n\
         void material(in MaterialIn m, inout MaterialOut o) {\n\
             float ripple = sin(m.world_pos.x * m.params[0] + m.time * 3.0);\n\
             o.base_color = vec3(0.02, 0.03, 0.05);\n\
             o.normal = normalize(m.normal + vec3(ripple * 0.15, 0.0, 0.0));\n\
         }\n",
    )
    .expect("temporary directory is writable");
    let puddle = CustomShader::compile(&source)?;

    let config = RenderConfig { custom_shaders: vec![puddle], ..RenderConfig::default() };
    let mut r = Renderer::headless(SIZE, &config)?;
    let (v, i) = scene::build_box_mesh(Vec3::splat(0.5), Vec2::ONE);
    let cube = r.create_mesh(&v, &i)?;

    let snow = r.create_material(&MaterialDesc { base_color: [0.8, 0.85, 0.9], ..Default::default() })?;
    let brass = r.create_material(&MaterialDesc {
        base_color: [0.8, 0.55, 0.25],
        reflective: Some(Reflective { metallic: 0.2, roughness: 0.35 }),
        ..Default::default()
    })?;
    let water = r.create_material(&MaterialDesc {
        reflective: Some(Reflective { metallic: 0.0, roughness: 0.15 }),
        custom: Some(Custom {
            shader: r.custom_shader("puddle").expect("in the config"),
            textures: [None; 4],
            params: [9.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        }),
        ..Default::default()
    })?;

    // Baked light: one page, two light layers. A real one comes from the baker; this one is two gradients.
    const N: u32 = 16;
    let gradient = |color: Vec3| (0..N * N).map(move |i| rgb9e5(color * ((i % N) as f32 / N as f32)));
    let texels: Vec<u32> = gradient(Vec3::new(0.25, 0.12, 0.04)).chain(gradient(Vec3::new(0.0, 0.05, 0.1))).collect();
    let desc = LightmapDesc { width: N, height: N, pages: 1, layers: 2, color: &texels, direction: None };
    let lightmap = Some(r.create_lightmap(&desc)?);
    let ground = Baked::Lightmap { page: 0, scale: Vec2::splat(0.9), offset: Vec2::splat(0.05) };

    // Probes for things that move: dim on the left, warm on the right.
    let probe = |v: Vec3| [rgb9e5(v); 6];
    let probes = [probe(Vec3::splat(0.02)), probe(Vec3::new(0.3, 0.15, 0.05))];
    let grid = ProbeGrid {
        origin: Vec3::new(-4.0, 0.0, 0.0),
        spacing: Vec3::splat(8.0),
        counts: UVec3::new(2, 1, 1),
        probes: &probes,
    };

    let mut env = Environment {
        ambient_sky: Vec3::splat(0.02),
        ambient_ground: Vec3::splat(0.01),
        sun: None,
        lightmap,
        sky: Some(Sky {
            zenith: Vec3::new(0.003, 0.008, 0.03),
            horizon: Vec3::new(0.03, 0.03, 0.06),
            texture: None,
            stars: 0.5,
            moon: Some(Moon { direction: Vec3::new(0.3, 0.3, -1.0), color: Vec3::splat(0.8), radius: 0.03 }),
        }),
        fog: Some(Fog { density: 0.03, falloff: 0.2, height: 0.0 }),
        shadow: Some(Shadow::Light { index: 0, strength: 1.0 }),
        ..Environment::default()
    };
    env.lights[0] = Some(Light {
        position: Vec3::new(2.5, 4.0, 1.5),
        range: 12.0,
        color: Vec3::new(1.0, 0.5, 0.15) * 25.0,
        spot: Some(Spot { direction: Vec3::new(-0.5, -1.0, -0.3), inner: 0.5, outer: 0.8 }),
    });

    let camera = Camera::perspective(
        Vec3::new(0.0, 2.2, 6.0),
        Vec3::new(0.0, 0.6, 0.0),
        Vec3::Y,
        55f32.to_radians(),
        r.aspect(),
        0.1,
        200.0,
    );
    let mut draws = DrawList::with_capacity(8);
    let mut scopes = Scopes::default();
    for frame in 0..30 {
        env.time = frame as f32 / 60.0;
        // The second lightmap layer: a lamp somebody switches.
        env.lightmap_intensity[1] = if frame < 15 { 0.0 } else { 1.0 };

        draws.clear();
        let slab = |x, y, z, w, h, d| Mat4::from_translation(Vec3::new(x, y, z)) * Mat4::from_scale(Vec3::new(w, h, d));
        draws.push(DrawItem { baked: ground, ..DrawItem::new(cube, snow, slab(0.0, -0.1, -5.0, 30.0, 0.2, 30.0)) })?;
        draws.push(DrawItem { baked: ground, ..DrawItem::new(cube, water, slab(2.0, 0.0, 2.0, 2.0, 0.02, 1.5)) })?;
        let at = Vec3::new(env.time * 2.0 - 0.5, 0.5, 0.0);
        let turn = Mat4::from_translation(at) * Mat4::from_rotation_y(env.time);
        let baked = Baked::Probe(grid.sample(at));
        draws.push(DrawItem { baked, casts_shadow: true, ..DrawItem::new(cube, brass, turn) })?;
        let feet = Vec3::new(at.x, 0.0, at.z);
        draws.push_blob(BlobShadow { position: feet, normal: Vec3::Y, radius: 0.9, strength: 0.5 })?;
        r.draw(SIZE, &camera, &env, &draws, &Layers::default(), &mut scopes)?;
    }
    println!("{:?}", r.stats());
    r.save_png(Path::new("target/example_lighting.png"))
}
