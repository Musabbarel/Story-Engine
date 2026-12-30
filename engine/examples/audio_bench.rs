//! Mixer cost: time to mix 32 active 3D voices per 10 ms buffer.
//! Run: cargo run --release -p story-engine --example audio_bench
use std::time::Instant;

use glam::Vec3;
use story_engine::audio::{Audio, PlayOptions, VOICES};

fn run(label: &str, pitch: f32, occlusion: f32) {
    let rate = 48_000;
    let mut audio = Audio::offline(rate);
    let samples: Vec<f32> = (0..rate as usize * 2).map(|i| (i as f32 * 0.05).sin() * 0.02).collect();
    let sound = audio.sound_from_mono(&samples, rate);
    for i in 0..VOICES {
        let at = Vec3::new(i as f32 - 16.0, 0.0, -4.0);
        let o = PlayOptions { looping: true, pitch, occlusion, volume: 0.5, ..Default::default() }.at(at, 1.0, 100.0);
        audio.play(&sound, o).unwrap();
    }
    let mut buf = vec![0.0f32; 480 * 2]; // 10 ms
    for _ in 0..200 {
        audio.render_into(&mut buf).unwrap(); // warm-up
    }
    let clock = CpuClock::new();
    let mut times = Vec::with_capacity(5000);
    let mut cpu_times = Vec::with_capacity(5000);
    for _ in 0..5000 {
        let (c0, t) = (clock.ns(), Instant::now());
        audio.render_into(&mut buf).unwrap();
        times.push(t.elapsed().as_secs_f64() * 1e6);
        if let (Some(a), Some(b)) = (c0, clock.ns()) {
            cpu_times.push((b - a) as f64 / 1e3);
        }
    }
    times.sort_by(f64::total_cmp);
    cpu_times.sort_by(f64::total_cmp);
    if !cpu_times.is_empty() {
        let mean = cpu_times.iter().sum::<f64>() / cpu_times.len() as f64;
        // The scheduler clock ticks coarsely, so only the mean over thousands of buffers is meaningful.
        println!(
            "{label:<34} CPU time (scheduler run time, ignores preemption): mean {mean:6.1} us ({:.3}% of 10 ms)",
            mean / 100.0
        );
    }
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let (p50, p99) = (times[times.len() / 2], times[times.len() * 99 / 100]);
    println!(
        "{label:<34} mean {mean:7.1} us ({:.3}% of 10 ms)  p50 {p50:7.1} us ({:.3}%)  p99 {p99:7.1} us ({:.3}%)  max {:.1} us",
        mean / 100.0,
        p50 / 100.0,
        p99 / 100.0,
        times[times.len() - 1]
    );
}

/// Reads this thread's scheduler run time (Linux), which is not affected by being preempted.
#[cfg_attr(not(unix), allow(dead_code))]
struct CpuClock(Option<std::fs::File>);

impl CpuClock {
    fn new() -> Self {
        Self(std::fs::File::open("/proc/thread-self/schedstat").ok())
    }

    #[cfg(not(unix))]
    fn ns(&self) -> Option<u64> {
        None
    }

    #[cfg(unix)]
    fn ns(&self) -> Option<u64> {
        use std::os::unix::fs::FileExt;
        let mut buf = [0u8; 64];
        let n = self.0.as_ref()?.read_at(&mut buf, 0).ok()?;
        std::str::from_utf8(&buf[..n]).ok()?.split_whitespace().next()?.parse().ok()
    }
}

fn main() {
    println!("32 looping 3D voices, 480 frames (10 ms) per buffer, 5000 buffers, single thread");
    run("pitch 1.0 (no interpolation)", 1.0, 0.0);
    run("pitch 1.01 (interpolation)", 1.01, 0.0);
    run("pitch 1.01 + occlusion low-pass", 1.01, 0.5);
}
