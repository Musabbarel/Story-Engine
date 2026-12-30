//! Writes `docs/ai/costs.md` from measurements, about 10 minutes. Run from the repo root:
//! `cargo run --release -p story-engine-cli --example costs`

use std::fmt::Write as _;
use std::process::Command;

use story_engine::app::{self, BenchOptions, BenchReport, SceneKind};
use story_engine::core::measure::CountingAlloc;
use story_engine::render::night::NightFeatures;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// Runs per line; the lowest value of each column is kept, so that other programs on the machine count less.
const RUNS: usize = 3;
/// Frame budgets of the plan, in ms.
const GPU_MS: f64 = 5.0;
const CPU_MS: f64 = 4.0;

fn load() -> String {
    let text = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    text.split_whitespace().next().unwrap_or("unknown").to_owned()
}

fn bench(features: NightFeatures) -> Vec<BenchReport> {
    let run = |_| {
        let scene = SceneKind::Night { features };
        let opts = BenchOptions {
            frames: 300,
            warmup: 60,
            scene,
            picture: app::Picture::default(),
            headless: true,
            size: app::OUTPUT_SIZE,
        };
        app::run_bench(opts).unwrap_or_else(|e| panic!("{e}"))
    };
    (0..RUNS).map(run).collect()
}

fn best(runs: &[BenchReport], value: impl Fn(&BenchReport) -> f64) -> f64 {
    runs.iter().map(value).fold(f64::INFINITY, f64::min)
}

fn gpu_table(out: &mut String) -> String {
    let none = NightFeatures::NONE;
    let mut lines = vec![("nothing, ambient light only", none)];
    for &name in NightFeatures::NAMES {
        lines.push((name, NightFeatures::parse(name).unwrap_or_else(|e| panic!("{e}"))));
    }
    lines.push(("everything", NightFeatures::ALL));
    out.push_str(
        "| feature | GPU mean | GPU p99 | p99 added | p99 share of 5 ms | CPU work mean | share of 4 ms |\n\
         |---|---|---|---|---|---|---|\n",
    );
    let mut base = None;
    let mut device = String::new();
    for (name, features) in lines {
        eprintln!("night: {name}");
        let runs = bench(features);
        device.clone_from(&runs[0].device);
        let gpu = |p99: bool| {
            best(&runs, |r| {
                let t = r.gpu_ms.as_ref().expect("this GPU has no timestamps");
                if p99 { t.p99 } else { t.mean }
            })
        };
        let (mean, p99, cpu) = (gpu(false), gpu(true), best(&runs, |r| r.cpu_work_ms.mean));
        let added = base.map_or(String::new(), |b| format!("{:+.2}", p99 - b));
        base.get_or_insert(p99);
        let (g, c) = (100.0 * p99 / GPU_MS, 100.0 * cpu / CPU_MS);
        let _ = writeln!(out, "| {name} | {mean:.2} | {p99:.2} | {added} | {g:.0}% | {cpu:.2} | {c:.0}% |");
    }
    device
}

/// The number that follows `key` in `line`.
fn after(line: &str, key: &str) -> Option<f64> {
    line.split_once(key)?.1.split_whitespace().next()?.trim_end_matches(',').parse().ok()
}

/// (label, mean us, p99 us)
type Row = (String, f64, Option<f64>);

/// Name in the first `width` characters, then `columns` numbers; mean is the first of them.
fn table_row(line: &str, width: usize, columns: usize, p99: usize) -> Option<Row> {
    let (name, rest) = line.split_at_checked(width)?;
    let n: Vec<f64> = rest.split_whitespace().filter_map(|v| v.trim_end_matches('%').parse().ok()).collect();
    (n.len() == columns).then(|| (name.trim().to_owned(), n[0], Some(n[p99])))
}

fn parse_row(example: &str, line: &str) -> Option<Row> {
    match example {
        "physics_bench" => table_row(line, 44, 4, 1),
        "bodies_bench" => table_row(line, 34, 6, 2),
        "items_bench" => Some(("256 live bullets, one step".into(), after(line, "us: mean")?, after(line, " p99"))),
        "npc_bench" => {
            let rate = if line.contains("all at 60 Hz") { "60" } else { "10" };
            let cpu = line.split_once("CPU time")?.1;
            let (mean, p99) = (after(cpu, "mean")?, after(cpu, "p99")?);
            Some((format!("16 NPCs at {rate} Hz, one step (CPU time)"), mean * 1e3, Some(p99 * 1e3)))
        }
        "story_bench" => {
            Some(("500 triggers, 200 interactables, one step".into(), after(line, " mean")?, after(line, " p99")))
        }
        "audio_bench" => {
            let (name, cpu) = line.split_once("CPU time")?;
            Some((format!("32 voices, {} (CPU time)", name.trim()), after(cpu, "mean")?, None))
        }
        _ => None,
    }
}

fn cpu_rows(example: &str) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for _ in 0..RUNS {
        eprintln!("{example}");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let done = Command::new(cargo)
            .args(["run", "--quiet", "--release", "-p", "story-engine", "--example", example])
            .output()
            .expect("cargo runs");
        assert!(done.status.success(), "{example}: {}", String::from_utf8_lossy(&done.stderr));
        let text = String::from_utf8_lossy(&done.stdout);
        let now: Vec<Row> = text.lines().filter_map(|l| parse_row(example, l)).collect();
        assert!(!now.is_empty(), "{example} changed its output, update parse_row:\n{text}");
        if rows.is_empty() {
            rows = now;
        } else {
            for (row, new) in rows.iter_mut().zip(now) {
                row.1 = row.1.min(new.1);
                row.2 = row.2.zip(new.2).map(|(a, b)| a.min(b));
            }
        }
    }
    rows
}

fn main() {
    let date = Command::new("date").arg("+%F %H:%M").output().expect("date runs");
    let date = String::from_utf8_lossy(&date.stdout).trim().to_owned();
    let start = load();

    let mut gpu = String::new();
    let device = gpu_table(&mut gpu);

    let mut cpu = String::from("| what | mean us | p99 us | budget | mean share |\n|---|---|---|---|---|\n");
    for (example, budget, budget_us) in [
        ("physics_bench", "physics 1 ms", 1000.0),
        ("bodies_bench", "physics 1 ms", 1000.0),
        ("items_bench", "game + story 1 ms", 1000.0),
        ("npc_bench", "game + story 1 ms", 1000.0),
        ("story_bench", "game + story 1 ms", 1000.0),
        ("audio_bench", "10 ms buffer, audio thread", 10_000.0),
    ] {
        for (name, mean, p99) in cpu_rows(example) {
            let p99 = p99.map_or("-".into(), |v| format!("{v:.1}"));
            let share = 100.0 * mean / budget_us;
            let _ = writeln!(cpu, "| {example}: {name} | {mean:.1} | {p99} | {budget} | {share:.1}% |");
        }
    }

    let text = format!(
        "<!-- GENERATED, do not edit by hand: cargo run --release -p story-engine-cli --example costs -->\n\
         # Measured costs\n\n\
         - date: {date}\n- device: {device}\n- 1-minute load average: {start} at the start, {end} at the end \
         ({cores} threads)\n- every number is the lowest of {RUNS} runs; nothing here fails a test when it \
         goes stale\n\n\
         ## GPU features\n\n\
         Night street (100k triangles, 500 draws, 1280x720 output), headless, 300 frames at 60 FPS, ms. Each \
         feature alone on the bare scene, so costs do not add up exactly. At 60 FPS the GPU runs at a low \
         clock; p99 is the cost there.\n\n{gpu}\n\
         ## CPU benches\n\n\
         Release examples in `engine/examples/`; run one for its full output. A share above 100% means the \
         case does not fit the budget on this machine at this load.\n\n{cpu}",
        end = load(),
        cores = std::thread::available_parallelism().map_or(0, std::num::NonZero::get),
    );
    std::fs::write("docs/ai/costs.md", text).expect("run from the repo root");
    println!("wrote docs/ai/costs.md");
}
