//! `story-engine bench --baseline FILE` and `--save-baseline FILE`: compare a run with a stored one.
//!
//! Counts, allocations and GPU memory repeat exactly on one build, so any growth fails. Times do not, so
//! they are the best (lowest) of [`RUNS`] runs and may grow by a margin. Both the margins and the choice of
//! values come from repeated runs of one build, quiet and loaded (docs/ai/bench.md).

use std::path::PathBuf;

use serde_json::{Map, Value, json};
use story_engine::app::{self, BenchOptions, Picture, SceneKind};
use story_engine::core::error::{self, EngineError};

/// Runs per check.
const RUNS: usize = 5;
const VERSION: u64 = 1;

/// Exact values: fail when larger than the baseline.
const EXACT: &[&str] = &[
    "allocs.per_frame_max",
    "allocs.total",
    "draw.draw_calls",
    "draw.shadow_draw_calls",
    "draw.triangles",
    "draw.shadow_casters",
    "draw.rejected",
    "gpu_memory.used_bytes",
    "gpu_memory.reserved_bytes",
    "late_pipelines",
    "validation_messages",
];

/// Times in ms: (value, allowed growth as a share of the baseline, smallest allowed growth in ms).
const TIMES: &[(&str, f64, f64)] = &[
    ("gpu_ms.mean", 0.30, 0.3),
    // No GPU p99: it follows the GPU clock, 1.5 or 4.3 ms for the same build. See docs/ai/bench.md.
    // Main-thread CPU time: wall time under load is several times the calm value and would always fail.
    ("cpu_thread_ms.mean", 0.60, 0.5),
    ("cpu_thread_ms.p99", 0.60, 1.0),
];

/// Settings that make two runs comparable.
const ID: &[&str] =
    &["scene", "device", "resolution", "internal_resolution", "build", "present_mode", "frames", "warmup_frames"];

#[derive(Debug, PartialEq)]
pub struct Gate {
    pub path: PathBuf,
    /// Write the baseline instead of comparing with it.
    pub save: bool,
    pub frames: u32,
    pub warmup: u32,
    pub scene: SceneKind,
    pub picture: Picture,
    pub size: (u32, u32),
    pub json: bool,
}

fn file_err(path: &std::path::Path, what: impl Into<String>) -> EngineError {
    EngineError::new(error::BASELINE_FILE, path.display().to_string(), what, "a baseline saved by this version")
}

fn number(report: &Value, name: &str) -> Option<f64> {
    report.pointer(&format!("/{}", name.replace('.', "/")))?.as_f64()
}

/// One run, with the scene settings that its name leaves out.
fn measure(gate: &Gate) -> Result<Value, EngineError> {
    let report = app::run_bench(BenchOptions {
        frames: gate.frames,
        warmup: gate.warmup,
        scene: gate.scene,
        picture: gate.picture,
        headless: true,
        size: gate.size,
    })?;
    let mut report = serde_json::to_value(&report).expect("report serializes");
    if let SceneKind::Stress { triangles, draws } = gate.scene {
        report["scene"] = json!(format!("stress {triangles} triangles {draws} draws"));
    }
    Ok(report)
}

/// Identity of the first run, the largest exact values and the smallest times of all runs.
fn summary(runs: &[Value]) -> Value {
    let id: Map<String, Value> = ID.iter().map(|&k| (k.into(), runs[0][k].clone())).collect();
    let mut values = Map::new();
    for &name in EXACT {
        let worst = runs.iter().filter_map(|r| number(r, name)).reduce(f64::max);
        values.extend(worst.map(|v| (name.into(), json!(v))));
    }
    // A GPU without timestamps has no GPU times; they are then left out.
    for &(name, ..) in TIMES {
        let best = runs.iter().filter_map(|r| number(r, name)).reduce(f64::min);
        values.extend(best.map(|v| (name.into(), json!(v))));
    }
    json!({ "story_engine_baseline": VERSION, "runs": runs.len(), "id": id, "values": values })
}

fn check_id(base: &Value, now: &Value) -> Result<(), EngineError> {
    let differs: Vec<&str> = ID.iter().copied().filter(|&k| base["id"][k] != now["id"][k]).collect();
    if differs.is_empty() {
        return Ok(());
    }
    let list = |v: &Value| differs.iter().map(|&k| format!("{k}={}", v["id"][k])).collect::<Vec<_>>().join(", ");
    Err(EngineError::new(error::BASELINE_MISMATCH, differs.join(", "), list(now), list(base)))
}

struct Row {
    name: &'static str,
    baseline: f64,
    measured: f64,
    allowed: f64,
}

impl Row {
    fn verdict(&self) -> &'static str {
        if self.measured > self.allowed {
            "WORSE"
        } else if self.measured < self.baseline {
            "better"
        } else {
            "ok"
        }
    }
}

fn compare(base: &Value, now: &Value) -> Vec<Row> {
    let exact = EXACT.iter().map(|&name| (name, 0.0, 0.0));
    exact
        .chain(TIMES.iter().copied())
        .filter_map(|(name, share, floor)| {
            let baseline = base["values"][name].as_f64()?;
            // A value the baseline has and this run lacks must not pass by disappearing.
            let measured = now["values"][name].as_f64().unwrap_or(f64::INFINITY);
            let allowed = baseline + (baseline * share).max(floor);
            Some(Row { name, baseline, measured, allowed })
        })
        .collect()
}

fn shown(name: &str, v: f64) -> String {
    if name.contains("_ms") { format!("{v:.3}") } else { format!("{v}") }
}

/// The whole table goes to `say`; all worse values are in the one error.
fn verdict(rows: &[Row], now: &Value, json: bool, say: &mut impl FnMut(&str)) -> Result<(), EngineError> {
    if json {
        let rows: Vec<Value> = rows
            .iter()
            .map(|r| {
                json!({"value": r.name, "baseline": r.baseline, "measured": r.measured,
                       "allowed": r.allowed, "verdict": r.verdict()})
            })
            .collect();
        let out = json!({"id": now["id"], "runs": now["runs"], "compared": rows});
        say(&serde_json::to_string_pretty(&out).expect("json"));
    } else {
        for &k in ID {
            say(&format!("{k}: {}", now["id"][k]));
        }
        say(&format!("runs: {} (times: best of the runs)", now["runs"]));
        say(&format!("{:<28}{:>12}{:>12}{:>12}  verdict", "value", "baseline", "measured", "allowed"));
        for r in rows {
            let [b, m, a] = [r.baseline, r.measured, r.allowed].map(|v| shown(r.name, v));
            say(&format!("{:<28}{b:>12}{m:>12}{a:>12}  {}", r.name, r.verdict()));
        }
    }
    let worse: Vec<&Row> = rows.iter().filter(|r| r.verdict() == "WORSE").collect();
    if worse.is_empty() {
        return Ok(());
    }
    let list = |sep: &str, v: fn(&Row) -> f64| {
        worse.iter().map(|r| format!("{}{sep}{}", r.name, shown(r.name, v(r)))).collect::<Vec<_>>().join(", ")
    };
    let subject = format!("{} of {} values", worse.len(), rows.len());
    Err(EngineError::new(error::BENCH_REGRESSION, subject, list("=", |r| r.measured), list("<=", |r| r.allowed)))
}

fn load(gate: &Gate) -> Result<Value, EngineError> {
    let text = std::fs::read_to_string(&gate.path).map_err(|e| file_err(&gate.path, e.to_string()))?;
    let base: Value = serde_json::from_str(&text).map_err(|e| file_err(&gate.path, e.to_string()))?;
    let complete = base["story_engine_baseline"] == json!(VERSION)
        && EXACT.iter().all(|&name| base["values"][name].is_number())
        && ID.iter().all(|&k| !base["id"][k].is_null());
    if complete { Ok(base) } else { Err(file_err(&gate.path, "not a complete baseline")) }
}

pub fn run(gate: &Gate, say: &mut impl FnMut(&str)) -> Result<(), EngineError> {
    // Read first: a bad file must not cost a minute of benching.
    let base = if gate.save { None } else { Some(load(gate)?) };
    let mut runs = vec![measure(gate)?];
    if let Some(base) = &base {
        check_id(base, &summary(&runs))?;
    }
    for _ in 1..RUNS {
        runs.push(measure(gate)?);
    }
    let now = summary(&runs);
    match base {
        Some(base) => verdict(&compare(&base, &now), &now, gate.json, say),
        None => {
            let text = serde_json::to_string_pretty(&now).expect("json");
            std::fs::write(&gate.path, &text).map_err(|e| file_err(&gate.path, e.to_string()))?;
            say(&if gate.json { text } else { format!("saved baseline {} ({RUNS} runs)", gate.path.display()) });
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(draw_calls: u64, gpu: f64) -> Value {
        json!({
            "scene": "night (all)", "device": "gpu", "resolution": [1280, 720], "internal_resolution": [427, 240],
            "build": "release", "present_mode": "none (headless)", "frames": 300, "warmup_frames": 60,
            "allocs": {"per_frame_max": 0, "total": 0},
            "draw": {"draw_calls": draw_calls, "shadow_draw_calls": 29, "triangles": 53250, "shadow_casters": 29,
                     "rejected": 0},
            "gpu_memory": {"used_bytes": 100, "reserved_bytes": 200}, "late_pipelines": 0, "validation_messages": 0,
            "gpu_ms": {"mean": gpu, "p99": gpu * 2.0}, "cpu_thread_ms": {"mean": 1.5, "p99": 2.5}
        })
    }

    fn check(base: &Value, now: &Value) -> Result<String, EngineError> {
        let mut out = String::new();
        verdict(&compare(base, now), now, false, &mut |s| out += s).map(|()| out)
    }

    #[test]
    fn counts_are_exact_and_times_have_a_margin() {
        let base = summary(&[report(498, 2.0)]);
        // One slow run among good ones is noise; 10% on the best run is inside the margin.
        assert!(check(&base, &summary(&[report(498, 9.0), report(498, 2.2)])).unwrap().contains("ok"));
        assert!(check(&base, &summary(&[report(497, 1.0)])).unwrap().contains("better"));
        let e = check(&base, &summary(&[report(499, 4.0)])).unwrap_err();
        assert_eq!(e.info.code, "E0010");
        for name in ["draw.draw_calls", "gpu_ms.mean"] {
            assert!(e.measured.contains(name) && e.limit.contains(name), "{e}");
        }
        // GPU times gone: not a pass.
        let mut blind = report(498, 2.0);
        blind["gpu_ms"] = Value::Null;
        assert!(check(&base, &summary(&[blind])).is_err());
    }

    #[test]
    fn refuses_another_setup_and_bad_files() {
        let base = summary(&[report(498, 2.0)]);
        let mut other = report(498, 2.0);
        other["device"] = json!("other");
        other["build"] = json!("dev");
        let e = check_id(&base, &summary(&[other])).unwrap_err();
        assert_eq!((e.info.code, e.subject.as_str()), ("E0009", "device, build"));
        let gate = |path: PathBuf| Gate {
            path,
            save: false,
            frames: 1,
            warmup: 0,
            scene: SceneKind::Empty,
            size: (64, 64),
            picture: Default::default(),
            json: false,
        };
        assert_eq!(load(&gate("/nonexistent/base.json".into())).unwrap_err().info.code, "E0008");
        let path = std::env::temp_dir().join(format!("story-engine-baseline-{}.json", std::process::id()));
        std::fs::write(&path, "{}").unwrap();
        assert_eq!(load(&gate(path.clone())).unwrap_err().info.code, "E0008");
        std::fs::write(&path, base.to_string()).unwrap();
        assert!(load(&gate(path.clone())).is_ok());
        std::fs::remove_file(path).unwrap();
    }
}
