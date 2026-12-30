//! Step time of 16 walking NPCs on 100k static triangles. Run: cargo run --release -p story-engine --example npc_bench
use std::time::Instant;

use glam::Vec3;
use story_engine::core::event::EventQueue;
use story_engine::core::measure::{CountingAlloc, max, mean, percentile, section_begin, section_end};
use story_engine::core::names::Names;
use story_engine::core::pool::WhenFull;
use story_engine::npc::{CharacterNames, NpcEvent, NpcInput, NpcSet, Npcs};
use story_engine::physics::{Bodies, BodiesConfig, StaticWorld, Triangle};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const GRID: usize = 224;
const STEPS: usize = 20_000;

#[repr(C)]
struct Timespec {
    seconds: i64,
    nanos: i64,
}
unsafe extern "C" {
    fn clock_gettime(clock: i32, out: *mut Timespec) -> i32;
}

/// CPU time of this thread in ms (Linux), so time spent preempted by other programs is not counted.
fn cpu_ms() -> f64 {
    let mut t = Timespec { seconds: 0, nanos: 0 };
    // SAFETY: CLOCK_THREAD_CPUTIME_ID (3) writes one timespec into the valid struct given.
    unsafe { clock_gettime(3, &mut t) };
    t.seconds as f64 * 1e3 + t.nanos as f64 / 1e6
}

/// Hilly ground, 224 x 224 m, as in `physics_bench`.
fn ground(x: f32, z: f32) -> Vec3 {
    Vec3::new(x, (x * 0.21).sin() * 1.6 + (z * 0.17).cos() * 1.3 + (x * 1.3 + z * 0.9).sin() * 0.12, z)
}

fn main() {
    let mut triangles = Vec::new();
    for x in 0..GRID {
        for z in 0..GRID {
            let (x, z) = (x as f32, z as f32);
            let [a, b, c, d] = [ground(x, z), ground(x, z + 1.0), ground(x + 1.0, z + 1.0), ground(x + 1.0, z)];
            triangles.extend([Triangle::new(a, b, c), Triangle::new(a, c, d)]);
        }
    }
    let world = StaticWorld::build(&triangles, &[]);

    // Sixteen pairs of points, 20 m apart, in a block around the middle.
    let (mut points, mut links, mut files) = (String::new(), String::new(), Vec::new());
    for i in 0..16 {
        let x = 90.0 + 3.0 * i as f32;
        for (end, z) in [("a", 100.0), ("b", 120.0)] {
            let p = ground(x, z);
            points += &format!("(name:\"{end}{i}\",at:({:?},{:?},{:?})),", p.x, p.y, p.z);
        }
        links += &format!("(\"a{i}\",\"b{i}\"),");
        let npc = format!(
            "(character:\"c\",start:\"a{i}\",look:(distance:8.0,angle:1.6),sight:(distance:25.0,angle:1.2),\
             route:(mode:Loop,stops:[(point:\"b{i}\"),(point:\"a{i}\")]))"
        );
        files.push((format!("n{i:02}"), npc));
    }
    let actions = [("idle", 1.0), ("walk", 1.0), ("run", 0.6), ("talk", 2.0), ("turn", 0.5)];
    let characters = [CharacterNames { name: "c", actions: &actions }];
    let files: Vec<(&str, &str)> = files.iter().map(|f| (f.0.as_str(), f.1.as_str())).collect();
    let text = format!("(points:[{points}],links:[{links}])");

    let near = Vec3::new(112.0, 5.0, 110.0);
    for (label, view) in [("all at 60 Hz", near), ("all at 10 Hz", Vec3::new(1000.0, 0.0, 0.0))] {
        let set =
            NpcSet::parse(&text, &files, &Names { characters: &characters, ..Names::NONE }, &[]).expect("valid data");
        let mut bodies = Bodies::new(BodiesConfig::default());
        let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
        let mut npcs = Npcs::new(set, &mut bodies).expect("valid config");
        npcs.log = false;
        let input = NpcInput { player: ground(112.0, 110.0), view, view_dir: Vec3::X };
        let mut times = Vec::with_capacity(STEPS);
        let mut cpu = Vec::with_capacity(STEPS);
        let (mut allocs, mut arrived, mut stuck, mut moving) = (0, 0, 0, 0usize);
        for step in 0..STEPS + 120 {
            // Not timed: the 16 NPC bodies are kinematic and nothing else moves.
            bodies.step(&world, &mut impacts);
            section_begin();
            let (start, start_cpu) = (Instant::now(), cpu_ms());
            npcs.step(&world, &mut bodies, &input);
            let (time, busy) = (start.elapsed(), cpu_ms() - start_cpu);
            let count = section_end();
            for e in npcs.events.drain() {
                arrived += u32::from(matches!(e, NpcEvent::Arrived { .. }));
                stuck += u32::from(matches!(e, NpcEvent::Stuck { .. }));
            }
            if step >= 120 {
                times.push(time.as_secs_f64() * 1e3);
                cpu.push(busy);
                allocs += count;
                moving += (0..npcs.len()).filter(|&i| npcs.anim(i).action != 0).count();
            }
        }
        println!(
            "16 npcs, {} triangles, {STEPS} steps, {label}: median {:.3} ms, mean {:.3} ms, p99 {:.3} ms, max {:.3} ms, \
             CPU time mean {:.3} ms, p99 {:.3} ms, {allocs} allocations, {:.1} walking on average, {arrived} arrivals, {stuck} stuck",
            triangles.len(),
            percentile(&times, 50.0),
            mean(&times),
            percentile(&times, 99.0),
            max(&times),
            mean(&cpu),
            percentile(&cpu, 99.0),
            moving as f64 / STEPS as f64,
        );
    }
}
