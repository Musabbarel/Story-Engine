//! Headless render example: one mesh, one texture, 20 instances. Run: cargo run -p story-engine --example render
use std::path::Path;

use glam::{Mat4, Vec2, Vec3};
use story_engine::core::error::EngineError;
use story_engine::core::measure::Scopes;
use story_engine::render::{
    Camera, DrawItem, DrawList, Environment, Layers, MaterialDesc, RenderConfig, Renderer, Texture, TextureArrayDesc,
    TextureData, Vertex,
};

fn main() -> Result<(), EngineError> {
    let mut renderer = Renderer::headless((1280, 720), &RenderConfig::default())?;

    // Loading: allocates and waits for the GPU.
    let corner = |x: f32, y: f32| {
        // uv (0, 0) is the top left texel. uv2 is for lightmaps later.
        let uv = Vec2::new(x + 0.5, 0.5 - y);
        Vertex::new(Vec3::new(x, y, 0.0), Vec3::Z, uv, uv)
    };
    let quad = [corner(-0.5, 0.5), corner(-0.5, -0.5), corner(0.5, -0.5), corner(0.5, 0.5)];
    let mesh = renderer.create_mesh(&quad, &[0, 1, 2, 0, 2, 3])?;
    let texture = renderer.create_texture_array(&TextureArrayDesc {
        width: 2,
        height: 2,
        data: TextureData::Rgba8 {
            layers: 1,
            pixels: &[230, 60, 50, 255, 240, 200, 80, 255, 60, 160, 90, 255, 60, 90, 200, 255],
            generate_mips: true,
        },
        srgb: true,
    })?;
    let material = renderer.create_material(&MaterialDesc {
        texture: Some(Texture { array: texture, layer: 0 }),
        unlit: true,
        ..MaterialDesc::default()
    })?;

    let (eye, target) = (Vec3::new(0.0, 1.0, 6.0), Vec3::ZERO);
    let camera = Camera::perspective(eye, target, Vec3::Y, 55f32.to_radians(), renderer.aspect(), 0.1, 100.0);
    let env = Environment::default();
    let mut draws = DrawList::with_capacity(20);
    let mut scopes = Scopes::default();

    // Drawing: allocates nothing.
    for _ in 0..3 {
        draws.clear();
        for i in 0..20 {
            let x = (i % 10) as f32 * 1.2 - 5.4;
            let z = (i / 10) as f32 * -2.0;
            draws.push(DrawItem::new(mesh, material, Mat4::from_translation(Vec3::new(x, 0.0, z))))?;
        }
        renderer.draw((1280, 720), &camera, &env, &draws, &Layers::default(), &mut scopes)?;
    }
    println!("{:?}", renderer.stats());
    renderer.save_png(Path::new("target/example_render.png"))
}
