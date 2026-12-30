use super::*;
use crate::core::{
    input::{ActionMap, InputSampler, Key, MouseButton, PadButton, RawEvent},
    measure,
};
use crate::story::{StoryConfig, wrap_subtitle};

fn ui() -> Ui<'static> {
    Ui::new(Font::load(DEFAULT_FONT, 1080, false).unwrap(), 1920, 2048)
}

#[test]
fn turkish_and_layout() {
    let mut ui = ui();
    let f = &ui.font;
    let s = Size::Subtitle;
    for c in "ABCÇDEFGĞHIİJKLMNOÖPRSŞTUÜVYZabcçdefgğhıijklmnoöprsştuüvyz←→…".chars() {
        assert!(f.contains(c));
        assert!(f.width(c.encode_utf8(&mut [0; 4]), s) > 0.);
        assert!(f.glyph(c, s).uv.2 > 0.);
    }
    assert!(!f.contains('Я'));
    assert!(f.width("AV", s) < f.width("A", s) + f.width("V", s));
    assert_eq!(f.width("", s), 0.);
    assert_eq!(f.lines("", s, 20.).count(), 0);
    assert_eq!(f.lines("Çağrı ışık\nş", s, f.width("Çağrı ", s)).collect::<Vec<_>>(), ["Çağrı", "ışık", "ş"]);
    assert_eq!(f.lines("şşş", s, 1.).collect::<Vec<_>>(), ["ş", "ş", "ş"]);
    let cfg = StoryConfig::default();
    let text = "İ".repeat(81);
    let mut ranges = Vec::new();
    wrap_subtitle(&text, cfg.chars_per_line as usize, &mut ranges);
    assert_eq!(ranges, [0..80, 80..160, 160..162]);
    let pages = ranges.chunks(cfg.lines_per_page as usize);
    assert_eq!(pages.len(), 2);
    for page in pages {
        ui.clear();
        ui.subtitle(None, page.iter().map(|r| &text[r.clone()]));
        assert_eq!(ui.vertices.len() / 4, 1 + page.iter().map(|r| r.len() / 2).sum::<usize>());
    }
    assert!(Font::load(DEFAULT_FONT, 720, true).unwrap().contains('Я'));
}

#[test]
fn clips_batches_and_fallback() {
    let mut ui = ui();
    let clip = Rect(10., 10., 20., 20.);
    ui.set_clip(clip);
    ui.rect(Rect(0., 0., 100., 100.), 5., WHITE);
    ui.nine_slice(1, Rect(5., 5., 30., 30.), 10., 0.25, WHITE);
    ui.text(Rect(0., 0., 100., 50.), "🐈🐈", Size::Body, Align::Left, WHITE);
    assert_eq!(ui.batches.len(), 3);
    assert_eq!(ui.batches[1].count, 54);
    assert!(ui.vertices.iter().all(|v| v.pos.iter().all(|x| (10.0..=30.).contains(x))));
    assert!(ui.indices.iter().all(|&i| (i as usize) < ui.vertices.len()));
    assert_eq!(ui.font.missing().collect::<Vec<_>>(), ['🐈']);
    let image = Image { rgba: &[12, 200, 50, 255], width: 1, height: 1 };
    let a = ui.raster([0; 4], &[image]);
    assert!(a.as_chunks::<4>().0.contains(&[12, 200, 50, 255]));
    assert_eq!(a, ui.raster([0; 4], &[image]));
    ui.clear();
    ui.text(Rect(0., 0., 100., 50.), "🐈", Size::Body, Align::Left, WHITE);
    assert_eq!(ui.font.missing().count(), 1);
    assert!(ui.raster([0; 4], &[]).as_chunks::<4>().0.contains(&WHITE));
}

#[test]
fn hud_safe_disjoint_and_allocation_free() {
    for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (1440, 1080)] {
        let mut ui = Ui::new(Font::load(DEFAULT_FONT, h, false).unwrap(), w, 1024);
        let safe = ui.safe().scaled(ui.font.scale);
        let mut bounds = [Rect::default(); 6];
        let mut last = 0;
        measure::section_begin();
        for (i, b) in bounds.iter_mut().enumerate() {
            match i {
                0 => ui.timings(60, &[("Sistem", 1.25); 7]),
                1 => ui.keys("Tuşlar", &[("Aç", "E"); 7]),
                2 => ui.choices(
                    &[
                        Choice { label: "Işık", disabled: None },
                        Choice { label: "İncele", disabled: Some("Kilitli") },
                        Choice { label: "Ver", disabled: None },
                        Choice { label: "Al", disabled: None },
                    ],
                    2,
                ),
                3 => ui.prompt("Etkileşim", 0.7),
                4 => ui.crosshair(),
                _ => ui.subtitle(Some("Çağrı"), ["Işığı söndür, Çağrı.", "Öğleden sonra görüşürüz."]),
            }
            let (mut x, mut y, mut right, mut bottom) = (f32::MAX, f32::MAX, 0f32, 0f32);
            for v in &ui.vertices[last..] {
                x = x.min(v.pos[0]);
                y = y.min(v.pos[1]);
                right = right.max(v.pos[0]);
                bottom = bottom.max(v.pos[1]);
            }
            assert!(right > x && bottom > y);
            assert!(
                x >= safe.0 - 0.001
                    && y >= safe.1 - 0.001
                    && right <= safe.0 + safe.2 + 0.001
                    && bottom <= safe.1 + safe.3 + 0.001
            );
            *b = Rect(x, y, right - x, bottom - y);
            last = ui.vertices.len();
        }
        assert_eq!(measure::section_end(), 0);
        ui.check().unwrap();
        assert_eq!(ui.batches.len(), 1);
        for (i, a) in bounds.iter().enumerate() {
            for b in &bounds[..i] {
                let r = a.intersect(*b);
                assert!(r.2 <= 0. || r.3 <= 0.);
            }
        }
    }
}

#[test]
fn subtitle_contrast_on_white() {
    let mut ui = ui();
    ui.subtitle(None, ["Işık"]);
    let px = ui.raster(WHITE, &[]);
    let i = (960 + 1920 * 948) * 4;
    let linear = |v: u8| ((v as f32 / 255. + 0.055) / 1.055).powf(2.4);
    let l = 0.2126 * linear(px[i]) + 0.7152 * linear(px[i + 1]) + 0.0722 * linear(px[i + 2]);
    assert!(1.05 / (l + 0.05) >= 4.5);
}

#[test]
fn subtitles_follow_the_settings() {
    let mut ui = ui();
    let width = |ui: &mut Ui, size| {
        ui.clear();
        ui.subtitle_size = size;
        ui.subtitle(None, ["Işığı söndür, Çağrı. Öğleden sonra görüş"]);
        let x = ui.vertices.iter().map(|v| v.pos[0]);
        x.clone().fold(0.0, f32::max) - x.fold(f32::MAX, f32::min)
    };
    let [small, medium, large] = [Size::Body, Size::Subtitle, Size::SubtitleLarge].map(|s| width(&mut ui, s));
    assert!(small < medium && medium < large && large < ui.safe().2, "{small} {medium} {large}");
    let boxed = ui.vertices.len();
    ui.subtitle_background = false;
    width(&mut ui, Size::Subtitle);
    // Every letter twice, no box.
    assert_eq!(ui.vertices.len(), 2 * (boxed - 4));
}

#[test]
fn menu_input() {
    let mut ui = ui();
    let map = ActionMap::from_ron_str(include_str!("menu.ron"), "menu").unwrap();
    let actions = MenuActions::bind(&map).unwrap();
    let mut sampler = InputSampler::new(map);
    let mut state = MenuState::default();
    let (mut slider, mut toggle, mut language) = (0.5, false, 0);
    let mut step = |ev: RawEvent, cursor| {
        sampler.apply(ev);
        let input = MenuInput { step: sampler.sample(), cursor };
        measure::section_begin();
        ui.clear();
        let result = ui.menu(
            "Menü",
            &mut [
                ("Geri", Item::Button),
                ("Ses", Item::Slider(&mut slider)),
                ("Aç", Item::Toggle(&mut toggle)),
                ("Dil", Item::Choice(&mut language, &["TR", "EN"])),
            ],
            &mut state,
            &actions,
            input,
        );
        assert_eq!(measure::section_end(), 0);
        (state.focus, result)
    };
    let key = |key| RawEvent::Key { key, down: true };
    let pad = |button| RawEvent::Pad { button, down: true };
    let p = [0., 0.];
    assert_eq!(step(key(Key::Enter), p), (0, Some(0)));
    step(RawEvent::Key { key: Key::Enter, down: false }, p);
    assert_eq!(step(key(Key::ArrowUp), p).0, 3);
    step(pad(PadButton::DPadLeft), p);
    step(RawEvent::Key { key: Key::ArrowUp, down: false }, p);
    assert_eq!(step(key(Key::ArrowUp), p).0, 2);
    step(pad(PadButton::South), p);
    assert_eq!(step(RawEvent::Mouse { button: MouseButton::Left, down: true }, [1270., 530.]).0, 1);
    assert!(slider > 0.5);
    assert!(toggle);
    assert_eq!(language, 1);
}

#[test]
fn errors() {
    assert_eq!(Font::load(&[], 1080, false).err().unwrap().info.code, "E0850");
    let mut ui = Ui::new(Font::load(DEFAULT_FONT, 720, false).unwrap(), 1280, 0);
    ui.crosshair();
    assert_eq!(ui.check().unwrap_err().info.code, "E0851");
    ui.clear();
    assert_eq!(ui.save_png(".", WHITE, &[]).unwrap_err().info.code, "E0852");
}
