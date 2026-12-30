//! Step time with 500 triggers (450 idle), 200 interactables, one dialogue and one sequence.
//! Run: `cargo run --release -p story-engine --example story_bench`

use std::fmt::Write as _;
use std::time::Instant;

use glam::Vec3;
use story_engine::core::measure::{self, CountingAlloc};
use story_engine::story::{Input, Space, Story};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const STEPS: usize = 100_000;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut triggers = String::new();
    // 450 idle: flag, event and far volumes. 50 busy: repeating timers and volumes the player crosses.
    for i in 0..150 {
        writeln!(triggers, r#"(id: "f{i}", on: Flag("never"), do: [Add("n", 1)]),"#)?;
        writeln!(triggers, r#"(id: "e{i}", on: Event("never"), do: [Add("n", 1)]),"#)?;
        let x = 100 + i * 3;
        writeln!(triggers, r#"(id: "v{i}", on: Enter(Sphere(center: ({x}, 0, 0), radius: 1)), do: [Add("n", 1)]),"#)?;
    }
    for i in 0..25 {
        writeln!(triggers, r#"(id: "t{i}", on: Timer(0.1), repeat: 0.0, do: [Add("n", 1)]),"#)?;
        writeln!(
            triggers,
            r#"(id: "w{i}", on: Enter(Sphere(center: (0, 0, 0), radius: 1)), repeat: 0.0, do: [Add("n", 1)]),"#
        )?;
    }
    let interactables: String = (0..200)
        .map(|i| {
            format!(r#"(id: "i{i}", prompt: "p", distance: 2, kind: Press, when: Is("n", Ge, 0), do: [Add("n", 1)]),"#)
        })
        .collect();
    let data = format!(
        r#"(flags: [Int("n", 0), Bool("never", false)], events: ["never", "go"], actors: [(id: "a", name: "p")],
        triggers: [{triggers} (id: "go", on: Event("go"), repeat: 0.0, do: [StartDialogue("d"), StartSequence("s")])],
        interactables: [{interactables}],
        dialogues: [(id: "d", nodes: [(id: "x", speaker: "a", line: "long", next: "y"),
            (id: "y", speaker: "a", line: "long", branches: [(when: Is("n", Ge, 0), next: "x")], next: "z"), (id: "z")])],
        sequences: [(id: "s", tracks: [[Wait(80000)], [Wait(0.5), Say("a", "long"), Wait(80000)]])])"#
    );
    let lang = r#"{"p": "Use", "long": "A subtitle long enough to wrap onto a second line of the screen, then more."}"#;
    let mut story = Story::from_sources(&[("s.ron", &data), ("lang/en.ron", lang)])?;
    let go = story.id(Space::Event, "go").ok_or("go")?;
    story.raise(go);

    let mut times = vec![0.0f64; STEPS];
    let mut events = 0u64;
    measure::section_begin();
    for (n, t) in times.iter_mut().enumerate() {
        // The player walks in and out of 25 volumes and looks at a different object each second.
        let input = Input {
            player: Vec3::new((n % 240) as f32 / 60.0, 0.0, 0.0),
            look: Some(((n / 60 % 200) as u16, 1.0)),
            use_held: n % 30 < 2,
            ..Input::default()
        };
        let start = Instant::now();
        story.step(&input);
        *t = start.elapsed().as_secs_f64() * 1e6;
        events += story.events.drain().count() as u64;
    }
    let allocs = measure::section_end();
    println!(
        "steps {STEPS}  mean {:.3} us  p99 {:.3} us  max {:.3} us  allocs {allocs}  events {events}  n={}",
        measure::mean(&times),
        measure::percentile(&times, 99.0),
        measure::max(&times),
        story.flag(0),
    );
    Ok(())
}
