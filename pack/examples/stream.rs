//! Loads a town of 100k triangles and 50 textures into the running night street and measures every frame. CPU work
//! leaves out waiting for the GPU, and for a core when other programs keep all of them busy.
//! Run: `cargo run --release -p story-engine-pack --example stream`

#[path = "../tests/common/mod.rs"]
mod common;

use std::io::Read;
use std::time::Instant;

use serde_json::json;
use story_engine::core::measure::{self, CountingAlloc, Scope, Scopes};
use story_engine::core::pacing::{Pacer, TARGET_FPS};
use story_engine::render::night::{NightFeatures, NightScene};
use story_engine::render::{DrawList, Renderer};
use story_engine_pack::pack;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const SIZE: (u32, u32) = (1280, 720);
const ROUNDS: usize = 20;

/// Milliseconds this thread was ready to run while other programs held all cores (Linux; 0 elsewhere).
fn queued() -> f64 {
    let mut text = [0; 96];
    let read = std::fs::File::open("/proc/thread-self/schedstat").and_then(|mut f| f.read(&mut text)).unwrap_or(0);
    let fields = std::str::from_utf8(&text[..read]).unwrap_or("");
    fields.split(' ').nth(1).and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0) / 1e6
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let detailed = std::env::args().any(|a| a == "--detailed");
    let mut g = common::Glb::default();
    for i in 0..50u32 {
        let side = match (detailed, i) {
            (false, _) => 256,
            (true, 0..12) => 1024,
            _ => 512,
        };
        let texture = g.png(&format!("t{i}"), side, side, &common::pattern(side, side, u64::from(i)));
        let material = g.material(&format!("m{i}"), Some(texture));
        let mesh = g.grid(&format!("house{i}"), if i < 48 { 32 } else { 21 }, Some(material));
        g.node(json!({"name": format!("house{i}"), "mesh": mesh, "translation": [i * 2, 0, 0],
            "extras": {"kind": "building"}}));
    }
    let dir = std::env::temp_dir().join(format!("story-engine-stream-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let (input, output) = (dir.join("town.glb"), dir.join("town.pak"));
    std::fs::write(&input, g.bytes())?;
    if detailed {
        std::fs::write(dir.join("asset-profile.ron"), r#""detailed""#)?;
    }
    let report = pack(&input, &output);
    assert!(report.ok(), "{report}");

    if detailed {
        let package = story_engine_pack::Package::load(&output)?;
        println!("compressed texture bytes: {}", package.texture_data.len());
    }
    let mut r = Renderer::headless(SIZE, &NightScene::config())?;
    let mut scene = NightScene::build(&mut r, NightFeatures::ALL)?;
    scene.prepare_ui(&mut r, SIZE)?;
    let camera = scene.camera;
    let mut draws = DrawList::with_capacity(NightScene::DRAWS);
    let (mut scopes, mut pacer) = (Scopes::default(), Pacer::new(TARGET_FPS, Instant::now()));
    // [idle, loading, unloading]: frame interval and CPU work in ms.
    let mut samples: [Vec<(f64, f64)>; 3] = std::array::from_fn(|_| Vec::with_capacity(10_000));
    let (mut most_allocs, mut frames, mut last, mut state, mut since) = (0, 0u32, Instant::now(), 0, 0u32);
    let (mut waits, mut requested) = (Vec::with_capacity(ROUNDS), Instant::now());
    let mut level = None;
    while waits.len() < ROUNDS || state != 0 {
        pacer.wait();
        let before = queued();
        let start = Instant::now();
        measure::section_begin();
        match (state, since) {
            (0, 30) => {
                // The path is copied for the thread: the one allocation of a load, outside the count.
                measure::section_end();
                r.load_level(&output)?;
                (state, since, requested) = (1, 0, Instant::now());
                measure::section_begin();
            }
            (1, _) if level.is_none() => level = r.take_level().transpose()?,
            _ => {}
        }
        if state == 1 && level.is_some() {
            waits.push(requested.elapsed().as_secs_f64() * 1e3);
            r.unload_level(level.take().expect("just looked"));
            (state, since) = (2, 0);
        }
        if state == 2 && since == 10 {
            (state, since) = (0, 0);
        }
        let env = scene.populate(frames as f32 / 60.0, &camera, &mut draws)?;
        let t = scopes.begin();
        scene.with_layers(&camera, |l| r.draw_layers(SIZE, &camera, &env, &draws, l, &mut scopes))?;
        scopes.end(Scope::Frame, t);
        let allocs = measure::section_end();
        let work = start.elapsed().as_secs_f64() * 1e3 - scopes.last_ms(Scope::FenceWait) - (queued() - before);
        if frames > 60 {
            most_allocs = allocs.max(most_allocs);
            samples[state].push(((start - last).as_secs_f64() * 1e3, work));
        }
        (last, frames, since) = (start, frames + 1, since + 1);
    }
    waits.sort_by(f64::total_cmp);
    println!("package {} bytes, {} triangles, {ROUNDS} loads", report.stats.package_bytes, report.stats.triangles);
    println!("from request to complete: median {:.0} ms, longest {:.0} ms", waits[ROUNDS / 2], waits[ROUNDS - 1]);
    for (name, s) in ["idle", "loading", "unloading"].into_iter().zip(&samples) {
        let (frame, work): (Vec<f64>, Vec<f64>) = s.iter().copied().unzip();
        println!(
            "{name:9} {:4} frames | interval p99 {:.2} max {:.2} ms | CPU work mean {:.2} p99 {:.2} max {:.2} ms",
            s.len(),
            measure::percentile(&frame, 99.0),
            measure::max(&frame),
            measure::mean(&work),
            measure::percentile(&work, 99.0),
            measure::max(&work)
        );
    }
    println!("allocations per frame: max {most_allocs}");
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}
