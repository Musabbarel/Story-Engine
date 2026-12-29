//! An animated character, a held item, UI, bloom and a color table in one picture.
//! Run: `cargo run -p angine-engine --example layers`. Writes target/shots/example_layers.png.

use angine_engine::anim::{Palette, Player, Update};
use angine_engine::core::error::AngineError;
use angine_engine::core::event::EventQueue;
use angine_engine::core::measure::Scopes;
use angine_engine::core::pool::WhenFull;
use angine_engine::render::models::{hand, person, person_actions, person_texel};
use angine_engine::render::scene::build_box_mesh;
use angine_engine::render::*;
use angine_engine::ui::{DEFAULT_FONT, Font, Ui};
use glam::{Mat4, Quat, Vec2, Vec3};

const SIZE: (u32, u32) = (1280, 720);

fn main() -> Result<(), AngineError> {
    let mut r = Renderer::headless(SIZE, &RenderConfig::default())?;

    // Load once. The coarse level is drawn when the person is small on screen.
    let body = person();
    let low = coarse_indices(&body.vertices, &body.indices);
    let mesh = r.create_mesh_with(&MeshDesc {
        vertices: &body.vertices,
        indices: &body.indices,
        low_indices: &low,
        skin: &body.skin,
    })?;
    let texels: Vec<u8> = (0..128 * 128)
        .flat_map(|i| person_texel(1, i % 128, i / 128).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))
        .collect();
    let data = TextureData::Rgba8 { layers: 1, pixels: &texels, generate_mips: true };
    let clothes = r.create_texture_array(&TextureArrayDesc { width: 128, height: 128, data, srgb: true })?;
    let texture = Some(Texture { array: clothes, layer: 0 });
    let clothes = r.create_material(&MaterialDesc { texture, ..Default::default() })?;
    let mut plain =
        |base_color, emissive| r.create_material(&MaterialDesc { base_color, emissive, ..MaterialDesc::default() });
    let (snow, skin) = (plain([0.7, 0.72, 0.78], [0.0; 3])?, plain([0.7, 0.42, 0.3], [0.0; 3])?);
    let lamp = plain([0.2; 3], [6.0, 3.0, 0.9])?;
    let (v, i) = build_box_mesh(Vec3::new(8.0, 0.1, 8.0), Vec2::ONE);
    let ground = r.create_mesh(&v, &i)?;
    let (grip, held_at) = hand(1.0, [0.9, 1.0, 1.1, 1.2], 0.9);
    let grip = r.create_mesh(&grip.vertices, &grip.indices)?;
    let (v, i) = build_box_mesh(Vec3::new(0.012, 0.05, 0.012), Vec2::ONE);
    let torch = r.create_mesh(&v, &i)?;

    let mut ui = Ui::new(Font::load(DEFAULT_FONT, SIZE.1, false)?, SIZE.0, 512);
    r.set_ui_textures(&ui.font, &[])?;
    r.post.bloom = Some(Bloom::default());
    r.post.color_table = Some(r.create_color_table(|c| c * Vec3::new(0.92, 0.98, 1.1))?);

    let camera =
        Camera::perspective(Vec3::new(0.0, 1.6, 0.0), Vec3::new(0.2, 1.1, -3.0), Vec3::Y, 1.1, r.aspect(), 0.1, 60.0)
            .with_held_fov(0.9);
    let env = Environment {
        background: Vec3::new(0.01, 0.015, 0.04),
        ambient_sky: Vec3::new(0.05, 0.06, 0.1),
        ambient_ground: Vec3::splat(0.03),
        sun: Some(Sun { direction: Vec3::new(-0.6, 0.7, 0.6), color: Vec3::new(0.5, 0.42, 0.35) }),
        shadow: Some(Shadow::Sun { radius: 4.0, strength: 1.0 }),
        ..Environment::default()
    };

    let mut player = Player::new(0, person_actions().action("walk").expect("built in"));
    let mut events = EventQueue::new(8, WhenFull::Reject);
    let (mut palette, mut draws, mut scopes) = (Palette::default(), DrawList::with_capacity(16), Scopes::default());
    for _ in 0..20 {
        // Every frame. Nothing here allocates.
        player.step(Update::Full, &mut events);
        player.render(1.0, &mut palette);

        draws.clear();
        draws.push(DrawItem::new(ground, snow, Mat4::from_translation(Vec3::new(0.0, -0.1, -3.0))))?;
        let pose = Some(draws.push_pose(&palette)?);
        let place = Mat4::from_rotation_translation(Quat::from_rotation_y(2.4), Vec3::new(0.1, 0.0, -3.0));
        draws.push(DrawItem { pose, casts_shadow: true, ..DrawItem::new(mesh, clothes, place) })?;
        let hand_at = Mat4::from_rotation_translation(Quat::from_rotation_z(0.35), Vec3::new(0.21, 1.33, -0.42));
        draws.push(DrawItem { held: true, ..DrawItem::new(grip, skin, hand_at) })?;
        let torch_at = hand_at * Mat4::from_translation(held_at);
        draws.push(DrawItem { held: true, ..DrawItem::new(torch, lamp, torch_at) })?;

        ui.clear();
        ui.subtitle(Some("Bekçi"), ["Işığı söndür, Çağrı."]);
        ui.check()?;
        let layers = Layers { ui: Some(&ui), ..Layers::default() };
        r.draw_layers(SIZE, &camera, &env, &draws, &layers, &mut scopes)?;
    }
    r.save_png("target/shots/example_layers.png".as_ref())
}
