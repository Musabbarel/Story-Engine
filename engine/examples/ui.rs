//! Run from the workspace root with cargo run --release -p angine-engine --example ui
use angine_engine::{
    core::{input::ActionMap, measure},
    ui::*,
};
use std::time::Instant;

#[global_allocator]
static ALLOC: measure::CountingAlloc = measure::CountingAlloc;
fn subtitle(ui: &mut Ui) {
    ui.subtitle(Some("Nöbetçi"), ["Işığı söndür, Çağrı.", "Öğleden sonra görüşürüz."]);
}
fn prompt(ui: &mut Ui) {
    ui.crosshair();
    ui.prompt("[E]  Pasaportu ver", 0.65);
}
fn choices(ui: &mut Ui) {
    ui.choices(
        &[
            Choice { label: "Çalışmaya geldim.", disabled: None },
            Choice { label: "Ailemi görmeye geldim.", disabled: None },
            Choice { label: "İzin belgesini göster.", disabled: Some("Belge bulunamadı") },
            Choice { label: "Görüşmeyi bitir.", disabled: None },
        ],
        1,
    );
}
fn timings(ui: &mut Ui) {
    ui.timings(60, &[("Fizik", 0.52), ("Çizim", 2.15), ("Hikâye", 0.07), ("Ses", 0.19)]);
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(Font::load(DEFAULT_FONT, 1080, false)?, 1920, 2048);
    let map = ActionMap::from_ron_str(include_str!("../src/ui/menu.ron"), "menu")?;
    let actions = MenuActions::bind(&map).unwrap();
    std::fs::create_dir_all("target/shots")?;
    for name in ["subtitle", "prompt", "choices", "settings", "timings", "sizes", "hud"] {
        ui.clear();
        match name {
            "subtitle" => subtitle(&mut ui),
            "prompt" => prompt(&mut ui),
            "choices" => choices(&mut ui),
            "settings" => {
                let mut state = MenuState { focus: 2, ..Default::default() };
                ui.menu(
                    "Ayarlar",
                    &mut [
                        ("Ses", Item::Slider(&mut 0.65)),
                        ("Fare hassasiyeti", Item::Slider(&mut 0.4)),
                        ("Dil", Item::Choice(&mut 0, &["Türkçe", "English"])),
                        ("Altyazı boyutu", Item::Choice(&mut 0, &["Normal", "Büyük"])),
                        ("Renk titreşimi", Item::Toggle(&mut false)),
                        ("Tam ekran", Item::Toggle(&mut true)),
                        ("Geri dön", Item::Button),
                    ],
                    &mut state,
                    &actions,
                    MenuInput::default(),
                );
            }
            "timings" => timings(&mut ui),
            "sizes" => {
                for (i, size) in [Size::Small, Size::Subtitle, Size::Large].into_iter().enumerate() {
                    ui.text(
                        Rect(100., 300. + 130. * i as f32, 1700., 120.),
                        "Işığı söndür, Çağrı. Öğleden sonra görüşürüz.",
                        size,
                        Align::Left,
                        [70, 150, 135, 255],
                    );
                }
            }
            _ => {
                subtitle(&mut ui);
                prompt(&mut ui);
                choices(&mut ui);
                timings(&mut ui);
                ui.keys("Tuşlar", &[("Etkileşim", "E"), ("Sıfırla", "R")]);
            }
        }
        for (theme, bg) in [("dark", [23, 34, 49, 255]), ("light", [245, 240, 225, 255])] {
            ui.save_png(format!("target/shots/ui-{name}-{theme}.png"), bg, &[])?;
        }
    }
    let mut samples = Vec::with_capacity(10000);
    for i in 0..10500 {
        measure::section_begin();
        let start = Instant::now();
        ui.clear();
        subtitle(&mut ui);
        prompt(&mut ui);
        choices(&mut ui);
        timings(&mut ui);
        ui.check()?;
        std::hint::black_box(ui.vertices());
        let us = start.elapsed().as_secs_f64() * 1e6;
        assert_eq!(measure::section_end(), 0);
        if i >= 500 {
            samples.push(us)
        }
    }
    println!(
        "mean {:.3} us, p99 {:.3} us, {} quads, {} batches, 0 allocations",
        measure::mean(&samples),
        measure::percentile(&samples, 99.),
        ui.indices().len() / 6,
        ui.batches().len()
    );
    Ok(())
}
