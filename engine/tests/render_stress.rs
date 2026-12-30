//! Keep two submissions in flight before replacing the headless image and HUD atlas.
use angine_engine::core::measure::Scopes;
use angine_engine::render::*;
use angine_engine::ui::{DEFAULT_FONT, Font, Ui};
use glam::Vec3;

#[test]
fn resize_between_frames() {
    let config = RenderConfig { pipeline_cache: None, ..Default::default() };
    let mut r = Renderer::headless((1280, 720), &config).unwrap();
    let camera = Camera::perspective(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y, 1., r.aspect(), 0.05, 100.);
    let mut scopes = Scopes::default();
    let draws = DrawList::with_capacity(0);
    let env = Environment::default();
    eprintln!("validation {}", r.validation());
    for size in [(1280, 720), (1, 1), (1, 2000), (1024, 768), (2560, 1080), (1920, 1080), (1280, 720)] {
        let mut ui = Ui::new(Font::load(DEFAULT_FONT, size.1, false).unwrap(), size.0, 4096);
        ui.crosshair();
        ui.subtitle(Some("Nöbetçi"), ["Çağrı, ışığı söndür.", "Görüşürüz."]);
        ui.check().unwrap();
        r.set_ui_textures(&ui.font, &[]).unwrap();
        let layers = Layers { ui: Some(&ui), ..Default::default() };
        for _ in 0..2 {
            r.draw_layers(size, &camera, &env, &draws, &layers, &mut scopes).unwrap();
        }
        assert_eq!(r.read_pixels().unwrap().len(), (size.0 * size.1 * 4) as usize);
        r.draw_layers(size, &camera, &env, &draws, &layers, &mut scopes).unwrap();
        r.draw_layers(size, &camera, &env, &draws, &layers, &mut scopes).unwrap();
    }
    drop(r);
    assert_eq!(validation_messages(), 0);
}
