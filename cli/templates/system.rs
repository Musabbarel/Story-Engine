//! Gameplay system `example`: counts timers down 10 times a second. Replace the body with your own logic.
//! Docs: docs/ai/systems.md.

use angine_engine::core::pool::{Pool, WhenFull};
use angine_engine::core::system::{Rate, StepContext, System, SystemSpec};

/// All five fields are mandatory. Ask in this order: is an event enough, is 10 Hz enough, is every step needed?
pub const SPEC: SystemSpec = SystemSpec {
    name: "example",
    budget_us: 200,
    rate: Rate::Hz(10),
    capacity: 64,
    when_full: WhenFull::RecycleOldest,
};

/// Data of the system, allocated once. Keep it in your world and return it from `AsMut`.
pub struct ExampleState {
    /// Seconds left per timer.
    pub timers: Pool<f32>,
    pub finished: u32,
}

impl Default for ExampleState {
    fn default() -> Self {
        Self { timers: Pool::new(SPEC.capacity, SPEC.when_full), finished: 0 }
    }
}

impl AsMut<ExampleState> for ExampleState {
    fn as_mut(&mut self) -> &mut ExampleState {
        self
    }
}

pub struct ExampleSystem;

impl<W: AsMut<ExampleState>> System<W> for ExampleSystem {
    const SPEC: SystemSpec = SPEC;

    fn run(&mut self, world: &mut W, ctx: StepContext) {
        let state = world.as_mut();
        let finished = &mut state.finished;
        state.timers.retain(|_, left| {
            *left -= ctx.dt;
            let running = *left > 0.0;
            *finished += u32::from(!running);
            running
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use angine_engine::core::system::Scheduler;

    #[test]
    fn a_timer_finishes_once() {
        let mut world = ExampleState::default();
        assert!(world.timers.spawn(0.5).is_some());
        let mut scheduler = Scheduler::new();
        scheduler.add_system(ExampleSystem).expect("valid spec");
        for _ in 0..60 {
            scheduler.step(&mut world);
        }
        assert_eq!(world.finished, 1);
        assert!(world.timers.is_empty());
    }
}
