//! Save slots and settings against real files. Everything lives in temporary directories.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use story_engine::core::input::{Button, InputConfig, Key};
use story_engine::core::measure::{CountingAlloc, section_begin, section_end};
use story_engine::save::{SaveStore, Settings, SubtitleSize, Target};
use story_engine::story::{SaveState, Space, Story, play};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Game {
    position: [f32; 3],
    facing: f32,
    zone: u16,
    vehicle: Option<u8>,
    counter: u64,
    padding: Vec<u8>,
}

fn game(counter: u64) -> Game {
    Game { position: [1.5, 0.0, -3.25], facing: 0.5, zone: 2, vehicle: Some(1), counter, padding: Vec::new() }
}

const PASSPORT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/passport");

fn passport() -> Story {
    let mut story = Story::load_dir(PASSPORT).unwrap();
    let name = story.id(Space::Text, "player").unwrap();
    story.set_text(name, "Deniz");
    story
}

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("story-engine-save-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn store(&self) -> SaveStore<Game> {
        SaveStore::open_in(&self.0, "1.0.0").unwrap()
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join("saves").join(name)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Saves, waits and returns the outcome code.
fn put(store: &SaveStore<Game>, slot: &str, counter: u64) -> Result<(), &'static str> {
    store.save(slot, "gate", 61, passport().save(), game(counter)).unwrap();
    store.flush();
    store.poll().unwrap().result.map_err(|e| e.info.code)
}

#[test]
fn round_trip_listing_and_backup() {
    let tmp = Temp::new();
    let store = tmp.store();
    assert!(store.list().unwrap().is_empty());
    assert_eq!(store.load("one").unwrap_err().info.code, "E0954");
    put(&store, "one", 1).unwrap();
    let loaded = store.load("one").unwrap();
    assert_eq!((&loaded.game, &loaded.story), (&game(1), &passport().save()));
    assert_eq!((loaded.meta.checkpoint.as_ref(), loaded.meta.play_seconds), ("gate", 61));
    assert_eq!(loaded.meta.game_version, "1.0.0");
    assert!(loaded.damaged.is_none() && loaded.meta.saved_unix > 0);
    assert!(!tmp.file("one.bak").exists() && !tmp.file("one.tmp").exists());
    put(&store, "one", 2).unwrap();
    put(&store, "auto", 3).unwrap();
    assert!(tmp.file("one.bak").exists());
    let list = store.list().unwrap();
    let names: Vec<&str> = list.iter().map(|s| s.slot.as_str()).collect();
    assert_eq!(names, ["auto", "one"]);
    assert!(list.iter().all(|s| s.problem.is_none() && s.meta.as_ref().unwrap().checkpoint == "gate"));
}

#[test]
fn listing_does_not_read_the_story() {
    let tmp = Temp::new();
    let store = tmp.store();
    put(&store, "a", 1).unwrap();
    // Damage inside the body only: the listing still shows the slot, loading rejects it.
    let mut data = fs::read(tmp.file("a.sav")).unwrap();
    let last = data.len() - 2;
    data[last] ^= 1;
    fs::write(tmp.file("a.sav"), data).unwrap();
    let list = store.list().unwrap();
    assert!(list[0].problem.is_none() && list[0].meta.is_some());
    assert_eq!(store.load("a").unwrap_err().info.code, "E0952");
}

#[test]
fn two_quick_saves_keep_the_newest_and_closing_waits() {
    let tmp = Temp::new();
    let story = passport().save();
    for round in 0..50 {
        let store = tmp.store();
        store.save("q", "a", 0, story.clone(), game(round * 2)).unwrap();
        store.save("q", "b", 0, story.clone(), game(round * 2 + 1)).unwrap();
        drop(store); // closing the game
        let loaded = tmp.store().load("q").unwrap();
        assert_eq!((loaded.game.counter, loaded.meta.checkpoint.as_ref()), (round * 2 + 1, "b"));
    }
}

#[test]
fn reports_name_the_target() {
    let tmp = Temp::new();
    let store = tmp.store();
    store.save("x", "c", 0, passport().save(), game(0)).unwrap();
    store.save_settings(&Settings::new(InputConfig::default())).unwrap();
    store.flush();
    let targets: Vec<Target> = std::iter::from_fn(|| store.poll()).map(|r| r.target).collect();
    assert_eq!(targets.len(), 2);
    assert!(matches!(targets[0], Target::Slot(n) if n.as_str() == "x"));
    assert_eq!(targets[1], Target::Settings);
    assert_eq!(store.save("../x", "c", 0, passport().save(), game(0)).unwrap_err().info.code, "E0951");
    assert_eq!(store.load("../x").unwrap_err().info.code, "E0951");
}

#[test]
fn every_truncation_and_bit_flip_is_detected() {
    let tmp = Temp::new();
    let store = tmp.store();
    put(&store, "s", 1).unwrap();
    put(&store, "s", 2).unwrap();
    let good = fs::read(tmp.file("s.sav")).unwrap();
    let check = |bytes: &[u8], what: String| {
        fs::write(tmp.file("s.sav"), bytes).unwrap();
        let loaded = store.load("s").unwrap();
        assert_eq!(loaded.game.counter, 1, "{what}: backup expected");
        let code = loaded.damaged.expect(&what).info.code;
        assert!(code == "E0952" || code == "E0953", "{what}: {code}");
        assert_eq!(fs::read(tmp.file("s.sav")).unwrap(), bytes, "{what}: the damaged file is left alone");
    };
    for len in 0..good.len() {
        check(&good[..len], format!("truncated to {len}"));
    }
    for bit in 0..good.len() * 8 {
        let mut bytes = good.clone();
        bytes[bit / 8] ^= 1 << (bit % 8);
        check(&bytes, format!("bit {bit}"));
    }
}

#[test]
fn damaged_files_are_set_aside_never_deleted() {
    let tmp = Temp::new();
    let store = tmp.store();
    put(&store, "s", 1).unwrap();
    put(&store, "s", 2).unwrap();
    fs::write(tmp.file("s.sav"), "junk").unwrap();
    assert_eq!(store.list().unwrap()[0].problem.as_ref().unwrap().info.code, "E0952");
    put(&store, "s", 3).unwrap();
    assert_eq!(fs::read(tmp.file("s.sav.damaged-1")).unwrap(), b"junk");
    assert_eq!(store.load("s").unwrap().game.counter, 3);
    // A damaged backup is kept too when the next save replaces it.
    fs::write(tmp.file("s.bak"), "old junk").unwrap();
    put(&store, "s", 4).unwrap();
    assert_eq!(fs::read(tmp.file("s.bak.damaged-1")).unwrap(), b"old junk");
    // Killed between the two renames: only the backup is there.
    fs::remove_file(tmp.file("s.sav")).unwrap();
    let loaded = store.load("s").unwrap();
    assert_eq!((loaded.game.counter, loaded.damaged.unwrap().info.code), (3, "E0952"));
    assert_eq!(store.list().unwrap()[0].slot.as_str(), "s");
    // Both gone bad: an error, both files still there.
    fs::write(tmp.file("s.sav"), "x").unwrap();
    fs::write(tmp.file("s.bak"), "y").unwrap();
    assert_eq!(store.load("s").unwrap_err().info.code, "E0952");
    assert!(store.list().unwrap()[0].meta.is_none());
    assert!(tmp.file("s.sav").exists() && tmp.file("s.bak").exists());
}

#[test]
fn a_save_that_cannot_be_read_back_is_refused() {
    let tmp = Temp::new();
    let store = tmp.store();
    put(&store, "s", 1).unwrap();
    let mut broken = game(2);
    broken.position[0] = f32::NAN;
    store.save("s", "c", 0, passport().save(), broken).unwrap();
    store.flush();
    assert_eq!(store.poll().unwrap().result.unwrap_err().info.code, "E0955");
    assert_eq!(store.load("s").unwrap().game, game(1));
}

#[cfg(target_os = "linux")]
#[test]
fn full_disk_keeps_the_previous_save() {
    if !std::path::Path::new("/dev/full").exists() {
        eprintln!("SKIP full_disk: no /dev/full to simulate a full disk");
        return;
    }
    let tmp = Temp::new();
    let store = tmp.store();
    put(&store, "s", 1).unwrap();
    std::os::unix::fs::symlink("/dev/full", tmp.file("s.tmp")).unwrap();
    assert_eq!(put(&store, "s", 2), Err("E0956"));
    let loaded = store.load("s").unwrap();
    assert!(loaded.game.counter == 1 && loaded.damaged.is_none());
    put(&store, "s", 3).unwrap();
    assert_eq!(store.load("s").unwrap().game.counter, 3);
}

#[cfg(unix)]
#[test]
fn read_only_directory_keeps_the_previous_save() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = Temp::new();
    let store = tmp.store();
    put(&store, "s", 1).unwrap();
    let dir = tmp.0.join("saves");
    let mode = |m| fs::set_permissions(&dir, fs::Permissions::from_mode(m)).unwrap();
    mode(0o555);
    if fs::write(dir.join("probe"), "").is_ok() {
        mode(0o755);
        eprintln!("SKIP read_only_directory: permissions are not enforced for this user (root?)");
        return;
    }
    let result = put(&store, "s", 2);
    let loaded = store.load("s");
    mode(0o755);
    assert_eq!(result, Err("E0956"));
    assert_eq!(loaded.unwrap().game.counter, 1);
}

// ------------------------------------------------------------------ kill -9

const CHILD_DIR: &str = "STORY_ENGINE_SAVE_KILL_DIR";

/// The process that gets killed. Does nothing unless `kill_at_random_moments` starts it.
#[test]
fn kill_child() {
    let Some(dir) = std::env::var_os(CHILD_DIR) else { return };
    let store: SaveStore<Game> = SaveStore::open_in(dir, "1.0.0").unwrap();
    let story = passport().save();
    let mut counter = store.load("k").map_or(0, |l| l.game.counter);
    let mut out = std::io::stdout();
    loop {
        counter += 1;
        let mut g = game(counter);
        g.padding = vec![7; (counter as usize % 8) * 2_000];
        store.save("k", "c", 0, story.clone(), g).unwrap();
        store.flush();
        store.poll().unwrap().result.unwrap();
        writeln!(out, "ack {counter}").unwrap();
        out.flush().unwrap();
    }
}

#[test]
fn kill_at_random_moments() {
    const KILLS: u32 = 300;
    let tmp = Temp::new();
    let store = tmp.store();
    put(&store, "k", 0).unwrap();
    let mut seed = 0x2545_f491_4f6c_dd1d_u64 ^ u64::from(std::process::id());
    let (mut floor, mut fallbacks, mut leftovers) = (0, 0, 0);
    for kill in 0..KILLS {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "kill_child", "--nocapture", "--test-threads=1"])
            .env(CHILD_DIR, &tmp.0)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let ack = |line: &str| line.split("ack ").nth(1).and_then(|n| n.trim().parse::<u64>().ok());
        // Wait for the first completed write so the kill lands in the loop, then wait 0..20 ms.
        let first = lines.by_ref().map(|l| l.unwrap()).find_map(|l| ack(&l)).expect("child saves");
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        std::thread::sleep(Duration::from_micros(seed % 20_000));
        child.kill().unwrap(); // SIGKILL on unix
        child.wait().unwrap();
        let acked = lines.map_while(Result::ok).filter_map(|l| ack(&l)).last().unwrap_or(first).max(first);
        leftovers += u32::from(tmp.file("k.tmp").exists());
        let loaded = store.load("k").unwrap_or_else(|e| panic!("kill {kill}: no loadable save\n{e}"));
        assert!(loaded.game.counter >= acked.max(floor), "kill {kill}: {} < {acked}", loaded.game.counter);
        assert_eq!(loaded.game.padding.len(), (loaded.game.counter as usize % 8) * 2_000);
        fallbacks += u32::from(loaded.damaged.is_some());
        floor = loaded.game.counter;
    }
    let damaged = fs::read_dir(tmp.0.join("saves"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().contains("damaged"))
        .count();
    println!(
        "{KILLS} kills, {KILLS} loadable, {floor} saves; {leftovers} left a temp file, {fallbacks} used the backup, \
         {damaged} damaged files"
    );
    assert_eq!(damaged, 0, "a kill must never leave a half-written save");
}

// ------------------------------------------------------------------ settings

fn bindings(pairs: &[(&str, Key)]) -> InputConfig {
    InputConfig {
        actions: pairs.iter().map(|&(n, k)| (n.to_owned(), vec![Button::Key(k)])).collect(),
        axes: BTreeMap::new(),
    }
}

#[test]
fn settings_round_trip() {
    let tmp = Temp::new();
    let store = tmp.store();
    let defaults = bindings(&[("jump", Key::Space), ("use", Key::KeyE)]);
    let (mut s, problems) = store.load_settings(&defaults);
    assert!(problems.is_empty() && s == Settings::new(defaults.clone()));
    s.volumes.music = 0.25;
    s.mouse_sensitivity = 2.5;
    s.invert_y = true;
    s.language = "tr".into();
    s.subtitle_size = SubtitleSize::Large;
    s.subtitle_background = false;
    s.hold_to_press = false;
    s.dither = false;
    s.window_size = (1920, 1080);
    s.fullscreen = true;
    s.frame_cap = 0;
    s.bindings = bindings(&[("jump", Key::KeyJ), ("use", Key::KeyE)]);
    store.save_settings(&s).unwrap();
    let (back, problems) = store.load_settings(&defaults);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(back, s);
}

#[test]
fn bad_values_fall_back_one_by_one_and_upgrades_keep_old_settings() {
    let tmp = Temp::new();
    let store = tmp.store();
    let file = tmp.0.join("settings.ron");
    let text = r#"{
        "volume_master": 99.0, "volume_music": 0.5, "mouse_sensitivity": "fast", "language": "../..",
        "frame_cap": 7, "window_size": (1, 1), "subtitle_size": Huge, "invert_y": true,
        "from_the_future": (a: 1),
        "bindings": (actions: { "jump": [Key(KeyJ)], "gone": [Key(KeyG)], "use": [] }),
    }"#;
    fs::write(&file, text).unwrap();
    // The game was updated: `run` is new and defaults to the key the player gave to `jump`.
    let defaults = InputConfig {
        actions: [
            ("jump".to_owned(), vec![Button::Key(Key::Space)]),
            ("run".to_owned(), vec![Button::Key(Key::KeyJ), Button::Key(Key::ShiftLeft)]),
            ("use".to_owned(), vec![Button::Key(Key::KeyE)]),
        ]
        .into(),
        axes: BTreeMap::new(),
    };
    let (s, problems) = store.load_settings(&defaults);
    let mut subjects: Vec<&str> = problems.iter().map(|p| p.subject.as_str()).collect();
    subjects.sort_unstable();
    assert_eq!(
        subjects,
        [
            "bindings \"gone\"",
            "bindings \"use\"",
            "frame_cap",
            "from_the_future",
            "language",
            "mouse_sensitivity",
            "subtitle_size",
            "volume_master",
            "window_size",
        ]
    );
    assert!(problems.iter().all(|p| p.info.code == "E0958"));
    let d = Settings::new(defaults.clone());
    assert_eq!((s.volumes.master, s.volumes.music, s.invert_y), (1.0, 0.5, true));
    assert_eq!((s.mouse_sensitivity, s.frame_cap, s.window_size), (d.mouse_sensitivity, 60, d.window_size));
    assert_eq!(s.language, "en");
    assert_eq!(s.bindings.actions["jump"], [Button::Key(Key::KeyJ)]);
    assert_eq!(s.bindings.actions["run"], [Button::Key(Key::ShiftLeft)]);
    assert_eq!(s.bindings.actions["use"], [Button::Key(Key::KeyE)]);
    // Saving keeps the unknown key for the version that owns it.
    store.save_settings(&s).unwrap();
    store.flush();
    assert!(fs::read_to_string(&file).unwrap().contains("\"from_the_future\": (a: 1)"));

    // A player binding that would leave a new action with no key at all is dropped alone.
    fs::write(&file, r#"{"bindings": (actions: { "jump": [Key(KeyK)], "use": [Key(KeyF)] })}"#).unwrap();
    let mut more = defaults.clone();
    more.actions.insert("kick".into(), vec![Button::Key(Key::KeyK)]);
    let (s, problems) = store.load_settings(&more);
    assert_eq!(problems.len(), 1);
    assert_eq!(s.bindings.actions["jump"], [Button::Key(Key::Space)]);
    assert_eq!(s.bindings.actions["use"], [Button::Key(Key::KeyF)]);
    assert_eq!(s.bindings.actions["kick"], [Button::Key(Key::KeyK)]);
}

#[test]
fn swapped_keys_survive_and_clashes_are_reported() {
    let tmp = Temp::new();
    let store = tmp.store();
    let file = tmp.0.join("settings.ron");
    let defaults = bindings(&[("jump", Key::Space), ("use", Key::KeyE)]);
    fs::write(&file, r#"{"bindings": (actions: { "jump": [Key(KeyE)], "use": [Key(Space)] })}"#).unwrap();
    let (s, problems) = store.load_settings(&defaults);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(s.bindings, bindings(&[("jump", Key::KeyE), ("use", Key::Space)]));
    fs::write(&file, r#"{"bindings": (actions: { "jump": [Key(KeyQ)], "use": [Key(KeyQ)] })}"#).unwrap();
    let (s, problems) = store.load_settings(&defaults);
    assert_eq!(problems.len(), 1);
    assert_eq!(s.bindings.actions["jump"], [Button::Key(Key::KeyQ)]);
    assert_eq!(s.bindings.actions["use"], [Button::Key(Key::KeyE)]);
}

#[test]
fn a_broken_settings_file_gives_defaults_and_is_kept() {
    let tmp = Temp::new();
    let store = tmp.store();
    let file = tmp.0.join("settings.ron");
    for junk in [&b"{ \"dither\": fal"[..], b"\xff\xfe"] {
        fs::write(&file, junk).unwrap();
        let (s, problems) = store.load_settings(&InputConfig::default());
        assert_eq!(s, Settings::new(InputConfig::default()));
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].info.code, "E0959");
        store.save_settings(&s).unwrap();
        store.flush();
        store.poll().unwrap().result.unwrap();
    }
    assert!(tmp.0.join("settings.ron.damaged-1").exists() && tmp.0.join("settings.ron.damaged-2").exists());
}

// ------------------------------------------------------------------ story and cost

/// Transcript without the time stamps and the closing flags and items lines.
fn lines(transcript: &str) -> (Vec<String>, String) {
    let (body, footer) = transcript.split_at(transcript.find("flags:").unwrap());
    (body.lines().map(|l| l.split_once("] ").unwrap().1.to_owned()).collect(), footer.to_owned())
}

#[test]
fn saving_in_the_middle_of_the_passport_story_gives_the_same_transcript() {
    let script = fs::read_to_string(format!("{PASSPORT}/play/script.ron")).unwrap();
    let (full, full_end) = lines(&play(&mut passport(), &script).unwrap());
    let commands: Vec<&str> = script.lines().map(str::trim).filter(|l| l.ends_with(',')).collect();
    for cut in 1..commands.len() {
        let tmp = Temp::new();
        let mut first = passport();
        let (head, _) = lines(&play(&mut first, &format!("[{}]", commands[..cut].concat())).unwrap());
        tmp.store().save("mid", "counter", 0, first.save(), game(0)).unwrap();
        let loaded = tmp.store().load("mid").unwrap();
        let mut second = Story::load_dir(PASSPORT).unwrap();
        second.restore(&loaded.story).unwrap();
        // Loading re-emits what is on screen; those lines are already in the first half.
        let restored = second.events.len();
        // The script driver is new, so tell it again what the player is looking at.
        let look = commands[..cut].iter().rev().find(|c| c.starts_with("Look")).filter(|c| c.starts_with("Look("));
        let resume = format!("[{}{}]", look.copied().unwrap_or_default(), commands[cut..].concat());
        let (mut tail, end) = lines(&play(&mut second, &resume).unwrap());
        let repeated = (tail.len() + head.len()).checked_sub(full.len()).expect("lines were lost");
        assert!(
            repeated <= restored + usize::from(look.is_some()),
            "cut {cut}: {repeated} extra, {restored} restored\n{head:?}\n{tail:?}"
        );
        assert_eq!([head, tail.split_off(repeated)].concat(), full, "cut {cut}");
        assert_eq!(end, full_end, "cut {cut}");
    }
}

#[test]
fn a_save_request_does_not_allocate() {
    let tmp = Temp::new();
    let store = tmp.store();
    let mut story = passport();
    let script = fs::read_to_string(format!("{PASSPORT}/play/script.ron")).unwrap();
    play(&mut story, &script).unwrap();
    let (mut snapshot_allocs, mut request_allocs) = (0, 0);
    // Sized up front: the pushes happen inside the counted sections.
    let (mut snapshot, mut request) = (Vec::with_capacity(300), Vec::with_capacity(300));
    for i in 0..300 {
        section_begin();
        let t = Instant::now();
        let state = story.save();
        snapshot.push(t.elapsed());
        snapshot_allocs = section_end().max(snapshot_allocs);
        let g = game(i);
        section_begin();
        let t = Instant::now();
        store.save("cost", "gate", 0, state, g).unwrap();
        request.push(t.elapsed());
        request_allocs = section_end().max(request_allocs);
        // Every other round the writer is busy with the previous request.
        if i % 2 == 1 {
            store.flush();
        }
    }
    let stats = |v: &mut Vec<Duration>| {
        v.sort_unstable();
        format!("median {:?}, p99 {:?}, max {:?}", v[v.len() / 2], v[v.len() * 99 / 100], v[v.len() - 1])
    };
    println!("Story::save: {}, {snapshot_allocs} allocations", stats(&mut snapshot));
    println!("SaveStore::save: {}, {request_allocs} allocations", stats(&mut request));
    assert_eq!(request_allocs, 0);
}

#[test]
fn repeated_checkpoint_allocates_nothing() {
    let tmp = Temp::new();
    let store = tmp.store();
    let mut story = passport();
    let put = |story: &Story| {
        section_begin();
        store.checkpoint("auto", "gate", 61, story, game(7)).unwrap();
        let allocs = section_end();
        store.flush();
        assert!(store.poll().unwrap().result.is_ok());
        allocs
    };
    assert!(put(&story) > 0, "the first checkpoint grows the buffer");
    for _ in 0..100 {
        assert_eq!(put(&story), 0);
    }
    let mut state = story.save();
    let mut times: Vec<Duration> = (0..300)
        .map(|_| {
            let start = Instant::now();
            story.save_into(&mut state);
            start.elapsed()
        })
        .collect();
    times.sort();
    println!("Story::save_into: median {:?}, max {:?}", times[150], times[299]);
    assert_eq!(store.load("auto").unwrap().story, story.save());
    // Changed state is written, not the stale buffer.
    let name = story.id(Space::Text, "player").unwrap();
    story.set_text(name, "Ali");
    assert_eq!(put(&story), 0);
    assert_eq!(store.load("auto").unwrap().story, story.save());
}

/// A reused snapshot must equal a fresh one while lists grow and shrink.
#[test]
fn save_into_matches_save_through_a_playthrough() {
    let mut reused = SaveState::default();
    let script = fs::read_to_string(format!("{PASSPORT}/play/script.ron")).unwrap();
    let commands: Vec<&str> = script.lines().map(str::trim).filter(|l| l.ends_with(',')).collect();
    for cut in 1..=commands.len() {
        let mut story = passport();
        play(&mut story, &format!("[{}]", commands[..cut].concat())).unwrap();
        story.save_into(&mut reused);
        assert_eq!(reused, story.save(), "cut {cut}");
    }
    passport().save_into(&mut reused);
    assert_eq!(reused, passport().save());
}
