//! Headless fracture benchmark and CPU contact sheet frames. Run from the workspace root.
use angine_engine::core::event::EventQueue;
use angine_engine::core::measure::{CountingAlloc, max, mean, percentile, section_begin, section_end};
use angine_engine::core::pool::WhenFull;
use angine_engine::fracture::{Definition, Fractures, Material, Record, SPAWNS};
use angine_engine::physics::{Bodies, BodiesConfig, BodyDesc, Collider, Pose, Shape, StaticWorld};
use glam::Vec3;
use std::time::Instant;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn cpu_ms() -> f64 {
    unsafe extern "C" {
        fn clock_gettime(clock: i32, out: *mut [i64; 2]) -> i32;
    }
    let mut time = [0; 2];
    // SAFETY: Linux LP64 timespec is two longs and time is writable for both.
    assert_eq!(unsafe { clock_gettime(3, &mut time) }, 0);
    time[0] as f64 * 1000.0 + time[1] as f64 / 1e6
}
#[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
fn cpu_ms() -> f64 {
    f64::NAN
}

fn center(i: usize) -> Vec3 {
    Vec3::new((i % 6) as f32 - 2.5, (i / 6) as f32 - 1.5, 0.0) * 0.2
}

fn frame(step: usize, points: &[(usize, Vec3)]) {
    let mut rgb = [22, 30, 40].repeat(960 * 360);
    for (i, point) in points {
        let x = (480.0 + point.x * 75.0) as i32;
        let y = (335.0 - point.y * 75.0) as i32;
        for row in (y - 7).max(0)..(y + 7).min(360) {
            for col in (x - 7).max(0)..(x + 7).min(960) {
                let at = ((row * 960 + col) * 3) as usize;
                rgb[at..at + 3].copy_from_slice(&[70 + (*i % 6) as u8 * 18, 180, 210]);
            }
        }
    }
    std::fs::create_dir_all("target/shots").unwrap();
    let file = std::fs::File::create(format!("target/shots/break-{step:03}.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 960, 360);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().unwrap().write_image_data(&rgb).unwrap();
}

fn main() {
    let limit = std::env::args().nth(1).map_or(SPAWNS, |s| s.parse().unwrap());
    let floor = Collider::new(0, Shape::cuboid(Vec3::new(20.0, 0.1, 20.0)).unwrap(), Pose::at(-Vec3::Y * 0.1));
    let world = StaticWorld::build(&[], &[floor]);
    let mut bodies = Bodies::new(BodiesConfig { bodies: 520, ..Default::default() });
    let mut impacts = EventQueue::new(1024, WhenFull::RecycleOldest);
    let mut f = Fractures::new(256);
    let hulls: Vec<_> = (0..24)
        .map(|i| {
            std::array::from_fn::<_, 8, _>(|j| {
                center(i) + Vec3::new((j & 1) as f32 - 0.5, ((j >> 1) & 1) as f32 - 0.5, (j >> 2) as f32 - 0.5) * 0.2
            })
        })
        .collect();
    let pieces: Vec<_> = hulls
        .iter()
        .enumerate()
        .map(|(i, h)| Record { mesh: i as u32, hull: h, center: center(i), mass: 1.0, radius: 0.174, neighbours: 0 })
        .collect();
    for i in 0..8 {
        let pose = Pose::at(Vec3::new((i as f32 - 3.5) * 1.5, 2.0 + i as f32 * 0.2, 0.0));
        let h = bodies.spawn(&BodyDesc::fixed(Shape::cuboid(Vec3::new(0.6, 0.4, 0.1)).unwrap(), pose)).unwrap();
        f.add(
            &bodies,
            h,
            Definition {
                mesh: 24,
                material: Material::Glass,
                threshold: None,
                anchors: 0,
                break_event: Some("fall"),
                pieces: &pieces,
            },
        )
        .unwrap();
    }
    let mut points = Vec::with_capacity(192);
    let mut wall = [0.0; 180];
    let mut cpu = wall;
    let mut physics = wall;
    let mut spawned = 0;
    for step in 0..wall.len() {
        section_begin();
        let start = Instant::now();
        let thread = cpu_ms();
        if step == 0 {
            assert_eq!(f.break_event(&mut bodies, "fall"), 8);
        }
        let n = f.step_with_limit(&mut bodies, limit);
        assert!(n <= limit);
        spawned += n;
        let before = cpu_ms();
        bodies.step(&world, &mut impacts);
        physics[step] = cpu_ms() - before;
        impacts.clear();
        points.clear();
        f.draw(&bodies, 0.5, |mesh, p| {
            points.push((mesh as usize, p.position() + p.rotation() * center(mesh as usize)))
        });
        cpu[step] = cpu_ms() - thread;
        wall[step] = start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(section_end(), 0);
        assert_eq!(points.len(), 192);
        if matches!(step, 0 | 30 | 42 | 60 | 179) {
            frame(step, &points);
        }
    }
    assert_eq!(spawned, 192);
    assert_eq!(bodies.stats().dropped_contacts, 0);
    println!(
        "8 x 24 hulls, N={limit}, 180 steps, allocs=0, bodies left={}, load={:?}",
        bodies.iter().count(),
        std::fs::read_to_string("/proc/loadavg").ok()
    );
    for (name, v) in [("thread", &cpu), ("wall", &wall), ("physics CPU", &physics)] {
        println!("{name} ms first {:.4} mean {:.4} p99 {:.4} max {:.4}", v[0], mean(v), percentile(v, 99.0), max(v));
    }
}
