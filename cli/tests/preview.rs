//! `story-engine preview` runs as a process on the models of the test world. Needs a Vulkan 1.3 GPU.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("story-engine-preview-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Tmp(dir)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn preview(model: &str, out: &PathBuf, more: &[&str]) -> Result<serde_json::Value, String> {
    let model = format!("{}/../game/assets/{model}", env!("CARGO_MANIFEST_DIR"));
    let o = Command::new(env!("CARGO_BIN_EXE_story-engine"))
        .args(["preview", &model, "--out"])
        .arg(out)
        .args(more)
        .output();
    let o = o.unwrap();
    if o.status.success() {
        Ok(serde_json::from_slice(&o.stdout).unwrap())
    } else {
        Err(String::from_utf8(o.stderr).unwrap())
    }
}

/// Width, height and file size.
fn png(path: &PathBuf) -> (u32, u32, usize) {
    let b = fs::read(path).unwrap();
    assert_eq!(&b[..8], b"\x89PNG\r\n\x1a\n");
    let word = |i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    (word(16), word(20), b.len())
}

#[test]
fn a_model_from_four_sides() {
    let t = Tmp::new("model");
    // The folder does not exist yet.
    let out = t.0.join("new/person.png");
    let v = preview("person.glb", &out, &["--size", "800x450", "--json"]).unwrap();
    assert_eq!(v["size_m"], serde_json::json!([0.61, 1.75, 0.307]));
    assert_eq!(v["triangles"], 444);
    assert_eq!(v["nodes"], serde_json::json!(["person"]));
    assert_eq!(v["skins"][0]["bones"].as_array().unwrap().len(), 17);
    assert_eq!(v["skins"][0]["sockets"][0], serde_json::json!({"name": "head", "bone": "head"}));
    assert_eq!(v["clips"][1], serde_json::json!({"name": "walk", "seconds": 1.0}));
    assert_eq!(v["sheet"]["labels"].as_array().unwrap().len(), 4);
    assert_eq!((&v["clip"], &v["validation_messages"]), (&serde_json::Value::Null, &0.into()));
    let (w, h, bytes) = png(&out);
    assert_eq!((w, h), (800, 450));
    assert!(bytes > 20_000, "{bytes} bytes: an empty picture?");
    // The package for the renderer is gone.
    assert_eq!(fs::read_dir(out.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn a_clip_with_its_checks() {
    let t = Tmp::new("clip");
    let out = t.0.join("walk.png");
    let v = preview("person.glb", &out, &["--clip", "walk", "--frames", "3", "--size", "800x450"]).unwrap();
    assert_eq!(v["sheet"]["labels"], serde_json::json!(["0.00 s", "0.50 s", "1.00 s"]));
    let c = &v["clip"]["skins"][0];
    assert_eq!(c["bad_bones"], serde_json::json!([]));
    assert_eq!(c["loop_seam"]["distance_mm"], 0.0);
    // game/assets/README.md: walk is made for 1.3 m/s.
    assert!((c["feet"]["ground_speed_m_s"][2].as_f64().unwrap() - 1.3).abs() < 0.01, "{c}");
    assert!(c["feet"]["largest_slide_mm"].as_f64().unwrap() < 1.0, "{c}");
    assert!(png(&out).2 > 20_000);

    // Its feet dip below the floor on the way down. The floor must stay where the character stood.
    let v = preview("person.glb", &out, &["--clip", "death", "--frames", "2", "--size", "800x450"]).unwrap();
    assert_eq!(v["floor"]["y"], 0.0);
}

#[test]
fn one_node_and_wrong_names() {
    let t = Tmp::new("node");
    let out = t.0.join("pistol.png");
    let v = preview("test_world.glb", &out, &["--node", "item_pistol", "--size", "480x270"]).unwrap();
    // Static and breakable neighbours neither appear nor count.
    assert_eq!((&v["triangles"], &v["size_m"]), (&326.into(), &serde_json::json!([0.045, 0.152, 0.24])));
    // `yard` is static: `pack` would merge it with others.
    let v = preview("test_world.glb", &out, &["--node", "yard", "--size", "480x270"]).unwrap();
    assert_eq!(v["size_m"], serde_json::json!([40.0, 0.3, 40.0]));
    fs::remove_file(&out).unwrap();

    for (model, flag, name, near) in [
        ("test_world.glb", "--node", "item_pistl", "closest: `item_pistol`"),
        ("person.glb", "--clip", "wolk", "closest: `walk`"),
        ("car.glb", "--clip", "walk", "this file has no clip"),
        ("car.glb", "--node", "driver_seat", "has no mesh to show"),
    ] {
        let e = preview(model, &out, &[flag, name]).unwrap_err();
        assert!(e.starts_with("E0011 preview_name") && e.contains(near) && e.contains("düzelt:"), "{e}");
        assert!(!out.exists());
    }
}
