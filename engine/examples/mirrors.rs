//! Flat surfaces that show the real scene: ice, water, a glass pane and a wall mirror (docs/ai/materials.md).
//! Run: `cargo run --release -p story-engine --example mirrors`. Writes `target/shots/mirror_*.png`.

use std::f32::consts::{PI, TAU};
use std::path::Path;

use glam::{Mat4, Quat, Vec2, Vec3};
use story_engine::anim::{Palette, Player};
use story_engine::core::error::EngineError;
use story_engine::core::measure::Scopes;
use story_engine::render::models::{person, person_actions, person_texel};
use story_engine::render::scene::build_box_mesh;
use story_engine::render::*;

const SIZE: (u32, u32) = (1280, 720);
const TEX: u32 = 256;

/// One layer; `texel` gets 0 to 1 across the texture.
fn texture(r: &mut Renderer, srgb: bool, texel: impl Fn(Vec2) -> [f32; 4]) -> Result<Texture, EngineError> {
    let at = |i: u32| Vec2::new((i % TEX) as f32 + 0.5, (i / TEX) as f32 + 0.5) / TEX as f32;
    let bytes = |c: [f32; 4]| c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    let pixels: Vec<u8> = (0..TEX * TEX).flat_map(|i| bytes(texel(at(i)))).collect();
    let data = TextureData::Rgba8 { layers: 1, pixels: &pixels, generate_mips: true };
    let array = r.create_texture_array(&TextureArrayDesc { width: TEX, height: TEX, srgb, data })?;
    Ok(Texture { array, layer: 0 })
}

/// Skate marks: how much of a scratch lies at `p`. Repeats at the border.
fn scratch(p: Vec2) -> f32 {
    let mut sum = 0.0f32;
    for i in 0..26 {
        let f = i as f32;
        let random = |k: f32| ((f * 12.9 + k * 78.2).sin() * 43758.5).fract().abs();
        let (center, radius) = (Vec2::new(random(1.0), random(2.0)), 0.15 + 0.33 * random(3.0));
        let from = (p - center + 0.5).rem_euclid(Vec2::ONE) - 0.5;
        let along = (from.y.atan2(from.x) / TAU + random(4.0)).fract();
        let line = 1.0 - ((from.length() - radius).abs() * TEX as f32 * 0.8).min(1.0);
        sum = sum.max(line * f32::from(along < 0.45) * (0.4 + 0.6 * random(5.0)));
    }
    sum
}

/// Normal map of a few crossing waves that repeat at the border.
fn ripples(p: Vec2) -> [f32; 4] {
    let mut slope = Vec2::ZERO;
    for (x, y, phase) in [(3.0, 5.0, 0.3), (-7.0, 4.0, 1.9), (11.0, 9.0, 4.0), (-5.0, 13.0, 2.6)] {
        let k = Vec2::new(x, y);
        slope += k * (k.dot(p) * TAU + phase).cos() * 0.012;
    }
    let n = Vec3::new(-slope.x, slope.y, 1.0).normalize() * 0.5 + 0.5;
    [n.x, n.y, n.z, 1.0]
}

/// Cones on a stem, with the origin at the root.
fn fir() -> (Vec<Vertex>, Vec<u32>) {
    let (mut v, mut i) = (Vec::new(), Vec::new());
    for (bottom, top, radius) in [(0.0, 1.2, 0.12), (0.8, 2.6, 1.3), (1.9, 3.6, 1.0), (2.9, 4.8, 0.7)] {
        for s in 0..8 {
            let at = |s: i32| Vec3::new((s as f32 * TAU / 8.0).sin(), 0.0, (s as f32 * TAU / 8.0).cos()) * radius;
            let (a, b, tip) = (at(s) + Vec3::Y * bottom, at(s + 1) + Vec3::Y * bottom, Vec3::Y * top);
            let n = (b - a).cross(tip - a).normalize();
            i.extend([0, 1, 2].map(|k| v.len() as u32 + k));
            v.extend([a, b, tip].map(|p| Vertex::new(p, n, Vec2::new(0.5, p.y), Vec2::ZERO)));
        }
    }
    (v, i)
}

fn main() -> Result<(), EngineError> {
    // `mirror_scale` switches mirrors on. The rest is the look of a sharp picture.
    let config = RenderConfig {
        native: true,
        anti_alias: true,
        smooth_textures: true,
        shadow_size: 2048,
        mirror_scale: 0.5,
        ..RenderConfig::default()
    };
    let mut r = Renderer::headless(SIZE, &config)?;
    let scratches = texture(&mut r, true, |p| {
        let s = scratch(p);
        // Alpha: scratches are matt, the ice between them is polished.
        [0.05 + 0.6 * s, 0.16 + 0.6 * s, 0.26 + 0.6 * s, 1.0 - 0.8 * s]
    })?;
    let waves = texture(&mut r, false, ripples)?;
    let clothes = texture(&mut r, true, |p| person_texel(1, (p.x * 128.0) as u32, (p.y * 128.0) as u32))?;
    let normal_map = |strength| Some(NormalMap { texture: waves, strength });

    let mut plain = |c: [f32; 3]| r.create_material(&MaterialDesc { base_color: c, ..Default::default() });
    let (snow, green, red, yellow) =
        (plain([0.8, 0.84, 0.9])?, plain([0.05, 0.12, 0.07])?, plain([0.6, 0.04, 0.05])?, plain([0.7, 0.5, 0.1])?);
    let coat = r.create_material(&MaterialDesc { texture: Some(clothes), ..Default::default() })?;
    let matt_ice = r.create_material(&MaterialDesc { texture: Some(scratches), ..Default::default() })?;
    let ice = r.create_material(&MaterialDesc {
        texture: Some(scratches),
        normal_map: normal_map(0.05),
        mirror: Some(Mirror { reflectance: 0.08, roughness: 0.05, distortion: 0.3 }),
        ..Default::default()
    })?;
    let water = r.create_material(&MaterialDesc {
        base_color: [0.01, 0.05, 0.06],
        normal_map: normal_map(0.5),
        mirror: Some(Mirror { reflectance: 0.04, ..Mirror::default() }),
        ..Default::default()
    })?;
    let glass = r.create_material(&MaterialDesc {
        base_color: [0.3, 0.5, 0.45],
        opacity: Some(0.1),
        mirror: Some(Mirror { reflectance: 0.25, ..Mirror::default() }),
        ..Default::default()
    })?;
    let wall_mirror = r.create_material(&MaterialDesc {
        base_color: [0.02; 3],
        mirror: Some(Mirror { reflectance: 0.92, ..Mirror::default() }),
        ..Default::default()
    })?;

    let (v, i) = build_box_mesh(Vec3::splat(0.5), Vec2::splat(4.0));
    let cube = r.create_mesh(&v, &i)?;
    let (v, i) = fir();
    let fir = r.create_mesh(&v, &i)?;
    let body = person();
    let desc = MeshDesc { vertices: &body.vertices, indices: &body.indices, skin: &body.skin, ..MeshDesc::default() };
    let body = r.create_mesh_with(&desc)?;

    let mut player = Player::new(0, person_actions().action("walk").expect("built in"));
    player.seek(0.4);
    let mut palette = Palette::default();
    player.render(1.0, &mut palette);

    let env = Environment {
        ambient_sky: Vec3::new(0.3, 0.34, 0.45),
        ambient_ground: Vec3::new(0.16, 0.16, 0.2),
        sun: Some(Sun { direction: Vec3::new(-0.7, 0.5, 0.4), color: Vec3::new(1.1, 0.85, 0.6) }),
        shadow: Some(Shadow::Sun { radius: 12.0, strength: 0.8 }),
        sky: Some(Sky {
            zenith: Vec3::new(0.16, 0.22, 0.42),
            horizon: Vec3::new(0.85, 0.66, 0.5),
            texture: None,
            stars: 0.0,
            moon: None,
        }),
        fog: Some(Fog { density: 0.006, falloff: 0.1, height: 0.0 }),
        ..Environment::default()
    };

    let mut draws = DrawList::with_capacity(256);
    let mut scopes = Scopes::default();
    for name in ["ice", "water", "glass", "wall"] {
        draws.clear();
        let block = |material, at: Vec3, size: Vec3| DrawItem {
            casts_shadow: true,
            ..DrawItem::new(cube, material, Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, at))
        };
        let ground = |material, at, size| DrawItem { casts_shadow: false, ..block(material, at, size) };
        // The lake has its surface at y = 0, a hand below the snow.
        // One plane per frame has a picture, the largest in view: the lake must not take it from the pane.
        let lake = match name {
            "ice" => ice,
            "water" => water,
            _ => matt_ice,
        };
        draws.push(ground(lake, Vec3::new(0.0, -0.25, -6.0), Vec3::new(18.0, 0.5, 14.0)))?;
        for (at, size) in [
            (Vec3::new(0.0, -0.4, -33.0), Vec3::new(90.0, 1.0, 40.0)),
            (Vec3::new(0.0, -0.4, 21.0), Vec3::new(90.0, 1.0, 40.0)),
            (Vec3::new(-29.0, -0.4, -6.0), Vec3::new(40.0, 1.0, 14.0)),
            (Vec3::new(29.0, -0.4, -6.0), Vec3::new(40.0, 1.0, 14.0)),
        ] {
            draws.push(ground(snow, at, size))?;
        }
        for i in 0..40 {
            let f = i as f32;
            let at = Vec3::new(f * 1.7 - 33.0, 0.1, -15.5 - (f * 2.4).sin().abs() * 9.0);
            let size = Vec3::splat(1.0 + 0.4 * (f * 1.3).sin());
            let place = Mat4::from_scale_rotation_translation(size, Quat::from_rotation_y(f), at);
            draws.push(DrawItem { casts_shadow: true, ..DrawItem::new(fir, green, place) })?;
        }
        let pose = Some(draws.push_pose(&palette)?);
        let person = |at: Vec3, turn: f32| DrawItem {
            pose,
            casts_shadow: true,
            ..DrawItem::new(body, coat, Mat4::from_rotation_translation(Quat::from_rotation_y(turn), at))
        };
        draws.push(person(Vec3::new(-1.6, 0.0, -4.0), 0.6))?;
        draws.push(person(Vec3::new(1.9, 0.0, -6.0), -1.2))?;
        draws.push(block(red, Vec3::new(0.4, 0.3, -3.6), Vec3::new(0.9, 0.6, 0.5)))?;
        let (mut eye, mut target) = (Vec3::new(0.0, 1.6, 0.6), Vec3::new(0.0, 0.5, -5.0));
        match name {
            // Three panes in one plane share one picture.
            "glass" => {
                for x in [-1.05, 0.0, 1.05] {
                    draws.push(ground(glass, Vec3::new(x, 1.25, -2.0), Vec3::new(1.0, 2.3, 0.02)))?;
                }
                draws.push(block(yellow, Vec3::new(0.9, 0.5, -0.4), Vec3::splat(0.7)))?;
                draws.push(person(Vec3::new(-0.7, 0.1, 0.4), PI))?;
                (eye, target) = (Vec3::new(1.4, 1.6, 2.6), Vec3::new(-0.2, 1.1, -2.0));
            }
            "wall" => {
                draws.push(block(yellow, Vec3::new(0.0, 1.4, -2.2), Vec3::new(5.0, 2.8, 0.2)))?;
                draws.push(ground(wall_mirror, Vec3::new(0.0, 1.4, -2.09), Vec3::new(2.6, 1.9, 0.02)))?;
                draws.push(block(red, Vec3::new(1.3, 0.5, -1.2), Vec3::splat(0.6)))?;
                (eye, target) = (Vec3::new(-0.9, 1.62, 1.0), Vec3::new(0.3, 1.3, -2.0));
                // The body of the player: only mirrors show it.
                let feet = Vec3::new(eye.x, 0.1, eye.z + 0.1);
                draws.push(DrawItem { in_mirrors: InMirrors::Only, ..person(feet, 0.0) })?;
                for (x, z) in [(3.0, 5.0), (0.8, 7.0), (-3.0, 6.0)] {
                    draws.push(DrawItem::new(fir, green, Mat4::from_translation(Vec3::new(x, 0.1, z))))?;
                }
            }
            _ => {}
        }
        let camera = Camera::perspective(eye, target, Vec3::Y, 1.0, r.aspect(), 0.1, 120.0);
        r.draw(SIZE, &camera, &env, &draws, &Layers::default(), &mut scopes)?;
        let s = r.stats();
        println!("{name}: {} instances, {} in the mirror, {} rejected", s.instances, s.mirror_instances, s.rejected);
        r.save_png(Path::new(&format!("target/shots/mirror_{name}.png")))?;
    }
    println!("validation: {} with {} messages", r.validation(), validation_messages());
    Ok(())
}
