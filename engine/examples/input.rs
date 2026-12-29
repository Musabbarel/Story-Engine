//! Input example without a window: bindings from RON, a tap between two steps, record and replay.
//! Run: cargo run -p angine-engine --example input
use angine_engine::core::input::{ActionMap, InputSampler, Key, RawEvent, Recorder, Replayer};

const BINDINGS: &str = r#"(
    actions: { "jump": [Key(Space), Pad(South)], "fire": [Mouse(Left)] },
    axes: { "move_x": [Keys(neg: KeyA, pos: KeyD), Pad(axis: LeftStickX)] },
)"#;

fn main() {
    let map = ActionMap::from_ron_str(BINDINGS, "inline").expect("valid bindings");
    // Resolve names once at setup; use the ids every step.
    let (jump, move_x) = (map.action("jump").unwrap(), map.axis("move_x").unwrap());
    let mut sampler = InputSampler::new(map.clone());
    let mut recorder = Recorder::new(600); // fixed: 10 s at 60 Hz

    // Window events arrive between steps. Space is pressed AND released before the next step.
    sampler.apply(RawEvent::Key { key: Key::Space, down: true });
    sampler.apply(RawEvent::Key { key: Key::Space, down: false });
    sampler.apply(RawEvent::Key { key: Key::KeyD, down: true });

    for n in 0..3 {
        let input = sampler.sample(); // once per fixed step
        recorder.record(input);
        println!(
            "step {n}: jump pressed={} held={} released={} move_x={}",
            input.pressed(jump),
            input.held(jump),
            input.released(jump),
            input.axis(move_x)
        );
    }

    // Save text, load it back: the same per-step sequence comes out.
    let text = recorder.to_text(&map);
    let mut replay = Replayer::from_text(&text, &map, "memory").expect("matches bindings");
    let replayed: Vec<_> = std::iter::from_fn(|| replay.next_step()).collect();
    assert_eq!(replayed, recorder.steps());
    println!("replayed {} steps, identical", replayed.len());

    // A bad file gives the fixed error format.
    if let Err(e) = ActionMap::from_ron_str("(actions: { \"jump\": [Key(Banana)] })", "bad.ron") {
        println!("{e}");
    }
}
