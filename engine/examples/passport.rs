//! The passport scene as data plus a few lines of Rust, played headless.
//! Run: `cargo run -p angine-engine --example passport`

use angine_engine::story::{Space, Story, play};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/passport");
    let mut story = Story::load_dir(dir)?;
    if let Some(name) = story.id(Space::Text, "player") {
        story.set_text(name, "Deniz");
    }
    let script = std::fs::read_to_string(format!("{dir}/play/script.ron"))?;
    print!("{}", play(&mut story, &script)?);
    Ok(())
}
