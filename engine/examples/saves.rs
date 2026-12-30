//! Save slots and settings in a temporary directory. Run: cargo run -p story-engine --example saves
use serde::{Deserialize, Serialize};
use story_engine::core::input::{Button, InputConfig, Key};
use story_engine::save::{SaveStore, Target};
use story_engine::story::Story;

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
