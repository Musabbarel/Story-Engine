//! The `test-dunyasi` binary without a window: it draws, records and replays. Needs a Vulkan GPU.

use std::process::Command;

fn run(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_test-dunyasi")).args(args).output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into(), String::from_utf8_lossy(&out.stderr).into())
}

#[test]
fn draws_records_and_replays_without_a_window() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (rec, shot) = (dir.join("program.rec"), dir.join("program.png"));
    let (rec, shot) = (rec.to_str().unwrap(), shot.to_str().unwrap());
    let report = |args: &[&str]| {
        let (ok, out, err) = run(args);
        assert!(ok, "{err}");
        let mut json: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(json["validation_messages"], 0, "{err}");
        assert_eq!(json["allocs"]["per_frame_max"], 0);
        assert!(json["draw"]["triangles"].as_u64().unwrap() > 1000 && json["draw"]["rejected"] == 0);
        // What a screenshot does not change.
        ["draw", "player", "frames"].map(|k| json[k].take())
    };
    let first = report(&["--headless", "--frames", "40", "--record", rec]);
    let again = report(&["--headless", "--frames", "40", "--input", rec, "--screenshot", shot, "--at", "20"]);
    assert_eq!(first, again);
    assert!(std::fs::metadata(shot).unwrap().len() > 10_000);

    let (ok, _, err) = run(&["--frames", "3"]);
    assert!(!ok && err.starts_with("E0"), "{err}");
}
