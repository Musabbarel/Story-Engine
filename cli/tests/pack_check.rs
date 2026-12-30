//! `story-engine pack` and `story-engine check` run as processes, the way agents run them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("story-engine-cli-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }
    fn write(&self, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn story_engine(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_story-engine")).args(args).output().unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (o.status.code().unwrap(), text(o.stdout), text(o.stderr))
}

fn json(s: &str) -> serde_json::Value {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("{e}: {s}"))
}

fn assert_fixed_format(err: &str, code: &str) {
    assert!(err.contains(code), "{err}");
    for label in ["ölçülen:", "sınır:", "düzelt:", "bilgi:"] {
        assert!(err.contains(label), "{label} missing: {err}");
    }
}

fn triangle(t: &Tmp) -> PathBuf {
    let mut bin = Vec::new();
    for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    t.write("tri.bin", bin);
    t.write(
        "tri.gltf",
        r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0,"name":"tri"}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],
        "bufferViews":[{"buffer":0,"byteLength":36}],"buffers":[{"uri":"tri.bin","byteLength":36}]}"#,
    )
}

#[test]
fn pack_writes_a_package_and_reports_it() {
    let t = Tmp::new("pack");
    let (input, out) = (triangle(&t), t.0.join("tri.pak"));
    let (code, stdout, stderr) =
        story_engine(&["pack", input.to_str().unwrap(), "--out", out.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let v = json(&stdout);
    assert_eq!(v["ok"], true);
    assert_eq!(v["stats"]["triangles"], 1);
    assert_eq!(v["stats"]["package_bytes"], fs::metadata(&out).unwrap().len());
    assert!(v["seconds"].is_number());

    let args = ["pack", input.to_str().unwrap(), "--out", out.to_str().unwrap(), "--bake", "preview"];
    let (code, stdout, stderr) = story_engine(&args);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("triangles 1"), "{stdout}");
}

#[test]
fn pack_failure_writes_nothing_and_keeps_the_old_package() {
    let t = Tmp::new("packbad");
    let bad = t.write("bad.glb", b"not a glb");
    let out = t.write("old.pak", b"old package");
    let (code, stdout, stderr) = story_engine(&["pack", bad.to_str().unwrap(), "--out", out.to_str().unwrap()]);
    assert_eq!((code, stdout.as_str()), (1, ""), "{stderr}");
    assert_fixed_format(&stderr, "E0701");
    assert_eq!(fs::read(&out).unwrap(), b"old package");
    assert_eq!(fs::read_dir(&t.0).unwrap().count(), 2, "no temporary file left");
    let (code, stdout, _) = story_engine(&["pack", bad.to_str().unwrap(), "--out", out.to_str().unwrap(), "--json"]);
    assert_eq!((code, &json(&stdout)["ok"]), (1, &serde_json::Value::Bool(false)));
}

#[test]
fn misspelled_flags_name_the_closest_one() {
    for (args, hint) in [
        (&["pack", "a.glb", "--ot", "a.pak"][..], "did you mean `--out`?"),
        (&["pack", "a.glb", "--out", "a.pak", "--bkae", "final"], "did you mean `--bake`?"),
        (&["check", "x", "--jsno"], "did you mean `--json`?"),
    ] {
        let (code, _, stderr) = story_engine(args);
        assert_eq!(code, 1);
        assert_fixed_format(&stderr, "E0002");
        assert!(stderr.contains(hint), "{stderr}");
    }
}

#[test]
fn the_example_data_is_clean() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/examples");
    let menu = root.join("../src/ui/menu.ron");
    let (code, stdout, stderr) = story_engine(&["check", root.to_str().unwrap(), menu.to_str().unwrap(), "--json"]);
    assert_eq!((code, stderr.as_str()), (0, ""), "{stdout}");
    let v = json(&stdout);
    assert_eq!(v["warnings"].as_array().unwrap().len(), 0, "{stdout}");
    for (kind, n) in
        [("story", 4), ("items", 3), ("explosives", 2), ("vehicles", 4), ("npcs", 5), ("effects", 10), ("input", 1)]
    {
        assert_eq!(v["checked"][kind], n, "{kind}: {stdout}");
    }
    assert!(!v["not_checked"].as_array().unwrap().is_empty(), "{stdout}");
}

#[test]
fn every_problem_of_every_kind_is_reported_at_once() {
    let t = Tmp::new("checkbad");
    t.write("model.glb", b"junk");
    t.write("effects/a.ron", "(oops: 1)");
    t.write("items/b.ron", "(model: ");
    t.write(
        "explosives/bomb.ron",
        "(inner: 9, outer: 5, damage: 1, kind: \"k\", impulse: 1, triggers: [Damage], effect: \"b\", sound: \"s\", \
         flash: (color: (1, 1, 1), intensity: 1, seconds: 1), shake: (strength: 1, seconds: 1))",
    );
    t.write("vehicles/van.ron", "(model: \"van\", mass: -5, half_extents: (1, 1, 2), drive: Wheeled())");
    t.write("npcs/points.ron", "(points: [(name: \"a\", at: (0, 0, 0))])");
    t.write("npcs/c.ron", "(character: \"x\", start: \"nowhere\")");
    t.write("story/story.ron", "(flags: ");
    t.write("story/lang/en.ron", "{}");
    t.write("characters/d.ron", "(actions: [])");
    t.write("budgets.ron", "{ \"ai\": }");
    t.write("input.ron", "(actions: { \"jump\": [] })");
    t.write("mystery.ron", "()");
    let (code, stdout, stderr) = story_engine(&["check", t.0.to_str().unwrap()]);
    assert_eq!(code, 1, "{stdout}");
    for code in ["E0701", "E1001", "E1052", "E0304", "E0203", "E0562", "E0563", "E1103"] {
        if code != "E1001" {
            assert_fixed_format(&stderr, code);
        }
    }
    for file in [
        "model.glb",
        "a.ron",
        "b.ron",
        "bomb.ron",
        "van.ron",
        "c.ron",
        "d.ron",
        "budgets.ron",
        "input.ron",
        "story.ron",
    ] {
        assert!(stderr.contains(file), "{file} not reported:\n{stderr}");
    }
    assert!(stderr.contains("nowhere"), "{stderr}");
    assert!(stdout.contains("E1200") && stdout.contains("mystery.ron"), "{stdout}");
}

#[test]
fn character_names_are_cross_checked_when_character_files_exist() {
    let t = Tmp::new("cross");
    t.write(
        "characters/guard.ron",
        r#"(actions: [(name: "idle", clip: "i"), (name: "walk", clip: "w"), (name: "run", clip: "r"),
            (name: "talk", clip: "t"), (name: "turn", clip: "u", events: [(time: 0.1, event: "step")])])"#,
    );
    t.write("npcs/points.ron", "(points: [(name: \"a\", at: (0, 0, 0))])");
    t.write("npcs/n.ron", "(character: \"gaurd\", start: \"a\")");
    let (code, _, stderr) = story_engine(&["check", t.0.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert_fixed_format(&stderr, "E1052");
    assert!(stderr.contains("did you mean `guard`?"), "{stderr}");
    t.write("npcs/n.ron", "(character: \"guard\", start: \"a\")");
    let (code, stdout, stderr) = story_engine(&["check", t.0.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}{stdout}");
}

#[test]
fn a_missing_path_and_an_unknown_file_named_directly_are_errors() {
    let t = Tmp::new("path");
    let (code, _, stderr) = story_engine(&["check", t.0.join("none").to_str().unwrap()]);
    assert_eq!(code, 1);
    assert_fixed_format(&stderr, "E1201");
    let file = t.write("mystery.ron", "()");
    let (code, _, stderr) = story_engine(&["check", file.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert_fixed_format(&stderr, "E1200");
}

#[test]
fn clip_names_are_cross_checked_against_model_animations() {
    let t = Tmp::new("clips");
    let gltf = fs::read_to_string(triangle(&t)).unwrap();
    let mut v = json(&gltf);
    let mut bin = fs::read(t.0.join("tri.bin")).unwrap();
    // One key at 1.0 s: input time, output translation.
    for f in [1.0f32, 0.0, 0.0, 0.0] {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    t.write("tri.bin", &bin);
    v["buffers"][0]["byteLength"] = bin.len().into();
    let views = v["bufferViews"].as_array_mut().unwrap();
    views.push(serde_json::json!({"buffer":0,"byteOffset":36,"byteLength":4}));
    views.push(serde_json::json!({"buffer":0,"byteOffset":40,"byteLength":12}));
    let accessors = v["accessors"].as_array_mut().unwrap();
    accessors
        .push(serde_json::json!({"bufferView":1,"componentType":5126,"count":1,"type":"SCALAR","min":[1],"max":[1]}));
    accessors.push(serde_json::json!({"bufferView":2,"componentType":5126,"count":1,"type":"VEC3"}));
    v["animations"] = serde_json::json!([{"name":"wave","samplers":[{"input":1,"output":2}],
        "channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}]);
    t.write("tri.gltf", v.to_string());
    let ok = r#"(actions: [(name: "hi", clip: "wave", events: [(time: 0.5, event: "step")])])"#;
    t.write("characters/a.ron", ok);
    let (code, stdout, stderr) = story_engine(&["check", t.0.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}{stdout}");
    t.write("characters/a.ron", ok.replace("wave", "wvae"));
    let (code, _, stderr) = story_engine(&["check", t.0.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stderr.contains("wvae") && stderr.contains("wave"), "{stderr}");
    t.write("characters/a.ron", ok.replace("0.5", "2.0"));
    let (code, _, stderr) = story_engine(&["check", t.0.to_str().unwrap()]);
    assert_eq!(code, 1, "event after the clip end: {stderr}");
}

#[test]
fn unknown_asset_profile_fails_every_reader() {
    let t = Tmp::new("asset-profile");
    let input = triangle(&t);
    t.write("asset-profile.ron", r#""detaled""#);
    let out = t.0.join("out.pak");
    let model = input.to_str().unwrap();
    let png = t.0.join("out.png");
    let dest = out.to_str().unwrap();
    for args in [
        vec!["check", t.0.to_str().unwrap()],
        vec!["pack", model, "--out", dest],
        vec!["pack", model, "--out", dest, "--bake", "preview"],
        vec!["preview", model, "--out", png.to_str().unwrap()],
    ] {
        let (code, stdout, stderr) = story_engine(&args);
        assert_eq!(code, 1);
        let text = format!("{stdout}{stderr}");
        assert_fixed_format(&text, "E0721");
        assert_eq!(text.matches("closest: detailed").count(), 1, "{text}");
        assert!(!png.exists());
        assert!(!out.exists());
    }
}

#[test]
fn new_game_is_ready_to_check_and_warns_about_missing_credits() {
    let t = Tmp::new("new-game");
    let dir = t.0.to_str().unwrap();
    let (code, out, err) = story_engine(&["new", "game", "night_shift", dir]);
    assert_eq!(code, 0, "{out}{err}");
    for file in ["STORY-ENGINE.txt", "CC0-1.0.txt", "THIRD-PARTY.txt"] {
        assert!(t.0.join("licenses").join(file).is_file());
    }
    let (code, out, err) = story_engine(&["check", "--json", dir]);
    assert_eq!((code, json(&out)["warnings"].as_array().unwrap().len()), (0, 0), "{out}{err}");
    // Only loading the level checks interactable names against its actual props.
    let paks = t.0.join("target/paks");
    story_engine_pack::cached_dir(&t.0.join("assets"), &paks, None).unwrap();
    story_engine::fps::Stage::load(&t.0.join("data"), &paks).unwrap_or_else(|e| panic!("{e}"));
    t.write("data/stage.ron", r#"(credits: (game: "Night Shift", author: " "))"#);
    let (code, out, err) = story_engine(&["check", dir]);
    assert_eq!(code, 0, "{out}{err}");
    assert_fixed_format(&format!("{out}{err}"), "E1202");
}

#[test]
fn a_game_folder_is_clean_and_its_stage_and_sounds_are_read() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../game/data");
    let (code, out, err) = story_engine(&["check", "--json", example.to_str().unwrap()]);
    assert_eq!((code, json(&out)["warnings"].as_array().unwrap().len()), (0, 0), "{out}{err}");

    let t = Tmp::new("stage");
    t.write("stage.ron", "(walk_speed: -1.0, props: [(name: \"gate\", as: Door(400.0))])");
    t.write("sounds.ron", "{ \"bell\": (0.0, 5.0, 880.0, 0.0) }");
    let (code, _, err) = story_engine(&["check", t.0.to_str().unwrap()]);
    assert_eq!(code, 1);
    for what in ["walk_speed", "`gate` Door", "sounds.ron `bell`"] {
        assert!(err.contains(what), "{what} missing: {err}");
    }
}
