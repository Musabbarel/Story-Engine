//! Packing and load time for a synthetic town: 100k triangles, 50 textures of 256x256.
//! Run: `cargo run --release -p story-engine-pack --example town`

#[path = "../tests/common/mod.rs"]
mod common;

use std::time::Instant;

use serde_json::json;
use story_engine_pack::{Package, pack};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut g = common::Glb::default();
    for i in 0..50u32 {
        let texture = g.png(&format!("t{i}"), 256, 256, &common::pattern(256, 256, u64::from(i)));
        let material = g.material(&format!("m{i}"), Some(texture));
        // 48 houses of 2048 triangles and 2 of 882: 100,068 in total.
        let mesh = g.grid(&format!("house{i}"), if i < 48 { 32 } else { 21 }, Some(material));
        g.node(json!({"name": format!("house{i}"), "mesh": mesh, "translation": [i * 2, 0, 0],
            "extras": {"kind": "building", "light_static": i % 2 == 0, "zone": format!("z{}", i / 10)}}));
    }
    let dir = std::env::temp_dir().join(format!("story-engine-town-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let (input, output) = (dir.join("town.glb"), dir.join("town.pak"));
    std::fs::write(&input, g.bytes())?;

    let start = Instant::now();
    let report = pack(&input, &output, None);
    let packed = start.elapsed().as_secs_f64() * 1e3;
    assert!(report.ok(), "{report}");

    let mut loads = Vec::new();
    for _ in 0..20 {
        let start = Instant::now();
        let p = Package::load(&output)?;
        loads.push(start.elapsed().as_secs_f64() * 1e3);
        std::hint::black_box(p);
    }
    loads.sort_by(f64::total_cmp);
    let s = &report.stats;
    let db = |f: fn(f64, f64) -> f64, from| s.textures.iter().map(|t| t.4).fold(from, f);
    println!(
        "glb {} B  package {} B  triangles {}  vertices {} -> {}  acmr {:.2} -> {:.2}",
        std::fs::metadata(&input)?.len(),
        s.package_bytes,
        s.triangles,
        s.vertices_in,
        s.vertices_out,
        s.acmr_before,
        s.acmr_after
    );
    println!("psnr {:.1}..{:.1} dB over {} textures", db(f64::min, 99.0), db(f64::max, 0.0), s.textures.len());
    println!("pack {packed:.0} ms  load median {:.2} ms  max {:.2} ms (file in page cache)", loads[10], loads[19]);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}
