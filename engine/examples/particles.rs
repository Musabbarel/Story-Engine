//! CPU preview and benchmark. Run from workspace root with --release.
use angine_engine::{
    core::measure::{self, CountingAlloc},
    particles::{CAPACITY, Effect, Instance, Particles},
    render::Camera,
};
use glam::Vec3;
use std::{fs::File, time::Instant};
#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;
fn camera(eye: Vec3) -> Camera {
    Camera::perspective(eye, eye - Vec3::Z, Vec3::Y, 1.1, 1.78, 0.01, 100.)
}
fn bench() {
    let snow = Effect::parse("bench", &include_str!("particles/effects/snow.ron").replace("1400", "4096")).unwrap();
    let mut p = Particles::default();
    p.start(&snow, Vec3::ZERO, 123).unwrap();
    let mut times = Vec::with_capacity(3000);
    let mut cpu = Vec::with_capacity(3000);
    for i in 0..3200 {
        let cam = camera(Vec3::X * (i as f32 / 3.));
        measure::section_begin();
        let now = Instant::now();
        let start = measure::thread_cpu_ms().unwrap_or(0.);
        p.step(&cam);
        std::hint::black_box(p.pack(&cam, 0.5));
        let cpu_us = (measure::thread_cpu_ms().unwrap_or(0.) - start) * 1e3;
        let us = now.elapsed().as_secs_f64() * 1e6;
        assert_eq!(measure::section_end(), 0);
        assert_eq!(p.live(), CAPACITY);
        if i >= 200 {
            times.push(us);
            cpu.push(cpu_us);
        }
    }
    times.sort_unstable_by(f64::total_cmp);
    cpu.sort_unstable_by(f64::total_cmp);
    println!(
        "4096 snow, 20 m/s, 3000 steps, mean {:.2} us p99 {:.2} us, CPU time of the thread mean {:.2} us p99 {:.2} us, 0 allocs",
        times.iter().sum::<f64>() / 3000.,
        times[2969],
        cpu.iter().sum::<f64>() / 3000.,
        cpu[2969],
    );
}
const W: usize = 427;
const H: usize = 240;
fn draw(img: &mut [[u8; 3]], q: Instance, frame: usize, scale: f32, x: f32, y: f32, add: bool) {
    let cx = x + q.position[0] * scale;
    let cy = y - q.position[1] * scale;
    let r = (q.size * scale * 0.5).max(0.8);
    let (s, c) = q.rotation.sin_cos();
    for j in (cy - r).max(0.) as usize..((cy + r).ceil() as usize).min(H) {
        for i in (cx - r).max(0.) as usize..((cx + r).ceil() as usize).min(W) {
            let dx = (i as f32 + 0.5 - cx) / r;
            let dy = (j as f32 + 0.5 - cy) / r;
            let (u, v) = (dx * c + dy * s, dy * c - dx * s);
            let d = u * u + v * v;
            let mask = match q.layer {
                1 => (1. - d).clamp(0., 1.).sqrt(),
                2 => (1. - u.abs() * r * 1.55).max(0.) * (1. - v.abs()),
                3 => f32::from(u.abs() < 0.8 && v.abs() < 0.55 && u + v < 0.85),
                _ => {
                    let noise = (u * 7. + (v * 6.).cos()).sin() * (v * 9. + u).cos();
                    (1. - d).max(0.).powi(2) * (0.78 + 0.22 * noise)
                }
            };
            let a = mask * q.colour[3] as f32 / 255.;
            let px = &mut img[j * W * 3 + frame * W + i];
            for (ch, b) in px.iter_mut().enumerate() {
                *b = (*b as f32 * if add { 1. } else { 1. - a } + q.colour[ch] as f32 * a + 0.5) as u8;
            }
        }
    }
}
fn main() {
    bench();
    std::fs::create_dir_all("target/shots").unwrap();
    for (name, steps, scale, x, y) in [
        ("cigarette", [42, 105, 225], 270., 170., 226.),
        ("breath", [6, 21, 42], 330., 66., 170.),
        ("snow", [1, 30, 60], 24., 213., 120.),
        ("rain", [1, 15, 30], 24., 213., 120.),
        ("chimney", [65, 160, 290], 51., 92., 226.),
        ("sparks", [5, 14, 27], 72., 213., 170.),
        ("dust", [5, 24, 58], 190., 162., 183.),
        ("debris", [5, 19, 39], 71., 213., 182.),
        ("flash", [1, 3, 5], 820., 90., 120.),
        ("muzzle_smoke", [4, 16, 34], 289., 62., 160.),
    ] {
        let f = Effect::load(format!("engine/examples/particles/effects/{name}.ron")).unwrap();
        let mut p = Particles::default();
        p.start(&f, Vec3::ZERO, 73).unwrap();
        let mut img = vec![[12, 18, 29]; W * H * 3];
        for step in 1..=steps[2] {
            let cam = camera(Vec3::Z * if matches!(name, "rain" | "snow") { 0. } else { 5. });
            p.step(&cam);
            if let Some(frame) = steps.iter().position(|&v| v == step) {
                let b = p.pack(&cam, 1.);
                for (items, add) in [(b.alpha, false), (b.additive, true)] {
                    for &q in items {
                        draw(&mut img, q, frame, scale, x, y, add)
                    }
                }
            }
        }
        let mut png = png::Encoder::new(
            File::create(format!("target/shots/particles-{name}.png")).unwrap(),
            (W * 3) as u32,
            H as u32,
        );
        png.set_color(png::ColorType::Rgb);
        png.write_header().unwrap().write_image_data(img.as_flattened()).unwrap();
    }
}
