//! Frame arena and fixed step example. Run: cargo run -p angine-engine --example core
use std::time::Duration;

use angine_engine::core::arena::FrameArena;
use angine_engine::core::error::AngineError;
use angine_engine::core::step::FixedStep;

fn main() {
    let mut arena = FrameArena::new(4096);
    let mut step = FixedStep::new();

    // Frame times: normal, fast, and one 200 ms hitch.
    for frame_ms in [16u64, 8, 8, 200] {
        let plan = step.advance(Duration::from_millis(frame_ms));
        for i in 0..plan.steps {
            // Per-step scratch lives until `reset`. References cannot survive the reset.
            let scratch = arena.alloc_slice_copy(&[i, i + 1]).expect("fits");
            assert_eq!(scratch.len(), 2);
        }
        println!(
            "frame {frame_ms:>3} ms: {} steps, alpha {:.2}, arena used {} B",
            plan.steps,
            plan.alpha,
            arena.used()
        );
        arena.reset();
    }
    println!(
        "total steps {}, dropped steps {}, arena high water {} B",
        step.total_steps(),
        step.dropped_steps(),
        arena.high_water()
    );

    // Exhaustion is an error, never a silent grow.
    let tiny = FrameArena::new(8);
    tiny.alloc(1u64).unwrap();
    let err: AngineError = tiny.alloc(1u64).unwrap_err().into();
    println!("{err}");
}
