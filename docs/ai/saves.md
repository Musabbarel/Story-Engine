# Saves and settings (`story_engine::save`)

Save slots and player settings on disk. `SaveStore<G>`: `G` is the game's part of a save (position,
facing, zone, vehicle, ...), any `Serialize + DeserializeOwned + Send` type.

## API

```rust
SaveStore::<G>::open(game_id, game_version)? // user data directory
SaveStore::<G>::open_in(dir, game_version)?  // a directory you choose (tests)
store.checkpoint(slot, checkpoint, play_seconds, &story, game)?   // queued, returns at once
store.poll() -> Option<SaveReport { target: Target::{Slot, Settings}, result }>
store.flush()                       // block until written
store.load(slot)? -> Loaded { meta, story, game, damaged: Option<EngineError> }
store.list()? -> Vec<SlotInfo { slot, meta: Option<SaveMeta>, problem: Option<EngineError> }>
store.load_settings(&default_bindings) -> (Settings, Vec<EngineError>)   // never fails
store.save_settings(&settings)?     // queued like a save
data_dir(game_id)? -> PathBuf
```

`SaveMeta { game_version, checkpoint, play_seconds, saved_unix }`. Restore with `story.restore(&loaded.story)`.
`load`, `list` and `load_settings` wait for pending writes first. Dropping the store waits too;
`std::process::exit` skips that, so drop the store before calling it.

## Files

Linux: `$XDG_DATA_HOME/<id>/`, else `$HOME/.local/share/<id>/`. Windows: `%APPDATA%\<id>\`.

    settings.ron
    saves/<slot>.sav     newest
    saves/<slot>.bak     the good save before it
    saves/<slot>.tmp     only while writing, or left by a killed process
    *.damaged-N          a file that failed its checks, set aside by the next write; never deleted

Game ids and slot names: 1-32 of `a-z 0-9 _ -`, starting with a letter or digit, not a Windows device name.

A save is a header line with lengths and checksums, then metadata JSON, then story and game JSON.

## Safety

A write goes: temporary file, `fsync`, old save renamed to `.bak`, temporary renamed to `.sav`, directory
`fsync` (Unix). A process killed at any point leaves the new save, the old save or the backup.

- `load` returns the backup with `damaged` set when the save is truncated, changed, missing or does not
  parse. Tell the player. With no usable backup it returns the error.
- `list` reads header and metadata only. It sees truncation, not damage inside the story; `load` does.
- A save that would not read back (a NaN position, for example) is refused with `E0955`.
- A new field in `G` needs `#[serde(default)]`. Story changes follow `docs/ai/story.md` (`renamed`, `removed`).

## Cost

`save` moves the data to the writer thread: 0 allocations, median 2 us, max 163 us over 300 requests
(release, `cargo test --release -p story-engine --test save a_save_request -- --nocapture`).
`checkpoint` snapshots the story with `Story::save_into` into a buffer the writer hands back: 0 allocations for
a repeated checkpoint (`repeated_checkpoint_allocates_nothing` in `engine/tests/save.rs`). The first one allocates, and
so does a story text that is longer than before. `prime` makes the buffers at load, so that the first one does not
either, and `checkpoint_with` also hands back a written game value for its memory. A game on `fps::Game` has both: no
checkpoint of it allocates (`a_checkpoint_allocates_nothing` in `game/tests/world.rs`). `Story::save()` allocates a fresh
snapshot every time (median 5 us, max 57 us, 27 allocations for the passport story): use it off the frame path.

## Settings

Fields of `Settings`: `volumes` (master, music, voice, effects, ambience: 0..=4), `mouse_sensitivity`
(0.05..=10), `invert_x`, `invert_y`, `language`, `subtitle_size` (Small, Medium, Large),
`subtitle_background`, `hold_to_press`, `dither`, `window_size`, `fullscreen`, `frame_cap` (0 = uncapped,
or 30..=1000), `crouch_toggle` (false), `camera_dip` (true), `bindings` (`InputConfig`, the format in `input.md`). The store only
keeps them. `fps::run` applies `volumes`, `mouse_sensitivity`, `invert_x`, `invert_y`, `dither`, `window_size`,
`fullscreen`, `frame_cap` (30 or else 60), `crouch_toggle` and `bindings`, and gives all of them to the game in `FirstPerson::settings`.
`fps::Game` applies `language`, `subtitle_size`, `subtitle_background`, `hold_to_press` (false: one press does what
otherwise wants the key held) and `camera_dip`. A window program of your own applies them itself and hands `frame_cap`
to `app::Program::frame_limit`; on a 60 Hz monitor only 60 and 30 look even.

`settings.ron` is a map, one key per value: `{ "volume_music": 0.5, "invert_y": true, }`.

- An unknown, mistyped or out-of-range value is reported (`E0958`) and only it takes its default.
  Unknown keys are written back unchanged.
- A syntax error anywhere gives all defaults (`E0959`); the next save keeps that file as `.damaged-N`.
- Missing keys take defaults, so older files keep working. Bindings are merged by action name: new
  actions get their default keys, minus keys the player uses elsewhere. A player binding that clashes,
  or would leave another action without a key, is reported and reset.

## Errors (E0950-E0960)

`story-engine explain <code>`: directory, name, damaged, version, not found, incompatible, write failed, queue
full (8 different targets waiting), setting value, settings file, read failed.

## Limits

- One game process per directory.
- No slot deletion, cloud sync or screenshots. macOS uses the Linux path.
- Crash safety is tested with `kill -9`, not with power cuts.

## Example (compiled: `cargo run -p story-engine --example saves`)

```rust
//! Save slots and settings in a temporary directory. Run: cargo run -p story-engine --example saves
use story_engine::core::input::{Button, InputConfig, Key};
use story_engine::save::{SaveStore, Target};
use story_engine::story::Story;
use serde::{Deserialize, Serialize};

/// The game's own part of a save.
#[derive(Debug, Serialize, Deserialize)]
struct Game {
    position: [f32; 3],
    facing: f32,
    zone: u16,
    #[serde(default)] // fields added later need this, or old saves stop loading
    vehicle: Option<u8>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut story = Story::load_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/passport"))?;
    // A real game calls `SaveStore::open("my-game", env!("CARGO_PKG_VERSION"))`.
    let dir = std::env::temp_dir().join(format!("story-engine-saves-example-{}", std::process::id()));
    let store: SaveStore<Game> = SaveStore::open_in(&dir, "0.1.0")?;

    // At a checkpoint: returns at once, a background thread writes.
    let game = Game { position: [4.0, 0.0, -2.0], facing: 1.57, zone: 1, vehicle: None };
    store.checkpoint("auto", "Border post", 754, &story, game)?;

    // Once per frame.
    store.flush(); // only so that the example has a report to print
    while let Some(report) = store.poll() {
        if let (Target::Slot(slot), Err(e)) = (report.target, &report.result) {
            eprintln!("save {} failed:\n{e}", slot.as_str());
        }
    }

    for info in store.list()? {
        if let Some(m) = info.meta {
            println!("slot {}: {} ({} s played)", info.slot.as_str(), m.checkpoint, m.play_seconds);
        }
    }
    let loaded = store.load("auto")?;
    story.restore(&loaded.story)?;
    if let Some(why) = loaded.damaged {
        println!("loaded the backup:\n{why}");
    }
    println!("zone {} at {:?}", loaded.game.zone, loaded.game.position);

    let defaults = InputConfig { actions: [("use".into(), vec![Button::Key(Key::KeyE)])].into(), ..Default::default() };
    let (mut settings, problems) = store.load_settings(&defaults);
    for p in &problems {
        eprintln!("{p}");
    }
    settings.volumes.music = 0.5;
    store.save_settings(&settings)?;

    drop(store); // waits for pending writes
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
```
