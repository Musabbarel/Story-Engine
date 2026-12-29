//! Fixed 60 Hz simulation step with an interpolation alpha.
//!
//! Time is kept in integer units (nanoseconds x 60), so a step is exactly 1_000_000_000 units and
//! 60 steps are exactly one second: no float drift.

use std::time::Duration;

pub const STEP_HZ: u32 = 60;
pub const MAX_STEPS_PER_FRAME: u32 = 4;
const STEP_UNITS: u64 = 1_000_000_000;

/// What to do this frame: run `steps` simulation steps, then render with `alpha`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepPlan {
    pub steps: u32,
    /// 0.0..1.0: how far the render time is between the last and the next simulation step.
    pub alpha: f32,
}

#[derive(Debug, Default)]
pub struct FixedStep {
    acc: u64,
    total_steps: u64,
    dropped_steps: u64,
}

impl FixedStep {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the real frame time. If more than `MAX_STEPS_PER_FRAME` steps are due, the extra whole
    /// steps are dropped (not simulated later) and counted in `dropped_steps`.
    pub fn advance(&mut self, frame: Duration) -> StepPlan {
        // u128 so even Duration::MAX cannot overflow: acc < 1e9 and ns * 60 < 2^128.
        let total = u128::from(self.acc) + frame.as_nanos() * u128::from(STEP_HZ);
        let due = total / u128::from(STEP_UNITS);
        let steps = due.min(u128::from(MAX_STEPS_PER_FRAME)) as u64;
        self.dropped_steps =
            self.dropped_steps.saturating_add(u64::try_from(due - u128::from(steps)).unwrap_or(u64::MAX));
        self.total_steps += steps;
        self.acc = (total % u128::from(STEP_UNITS)) as u64;
        StepPlan { steps: steps as u32, alpha: (self.acc as f64 / STEP_UNITS as f64) as f32 }
    }

    pub fn total_steps(&self) -> u64 {
        self.total_steps
    }

    /// Whole steps of time that were thrown away because a frame took too long.
    pub fn dropped_steps(&self) -> u64 {
        self.dropped_steps
    }

    /// Seconds of simulated time per step.
    pub fn dt_seconds() -> f32 {
        1.0 / STEP_HZ as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(m: f64) -> Duration {
        Duration::from_secs_f64(m / 1000.0)
    }

    #[test]
    fn sixty_hz_frames_give_one_step_each() {
        let mut s = FixedStep::new();
        let mut steps = 0;
        for _ in 0..600 {
            steps += s.advance(Duration::from_nanos(16_666_667)).steps;
        }
        assert!((599..=600).contains(&steps), "{steps}");
    }

    #[test]
    fn faster_frames_accumulate_and_alpha_is_fraction() {
        let mut s = FixedStep::new();
        let p = s.advance(ms(8.0));
        assert_eq!(p.steps, 0);
        assert!((p.alpha - 0.48).abs() < 1e-3);
        let p = s.advance(ms(8.0));
        assert_eq!(p.steps, 0);
    }

    #[test]
    fn exact_second_is_sixty_steps() {
        let mut s = FixedStep::new();
        let mut n = 0;
        for _ in 0..1000 {
            n += s.advance(Duration::from_millis(1)).steps;
        }
        assert_eq!(n, 60);
        assert_eq!(s.dropped_steps(), 0);
    }

    #[test]
    fn huge_durations_do_not_overflow() {
        let mut s = FixedStep::new();
        s.advance(Duration::from_millis(1));
        let p = s.advance(Duration::MAX);
        assert_eq!(p.steps, 4);
        assert!(s.dropped_steps() > 1_000_000_000_000);
        assert!(p.alpha < 1.0);
    }

    #[test]
    fn long_frame_is_capped_and_excess_dropped() {
        let mut s = FixedStep::new();
        let p = s.advance(Duration::from_secs(1)); // 60 steps due
        assert_eq!(p.steps, 4);
        assert_eq!(s.dropped_steps(), 56);
        assert!(p.alpha < 1.0);
        // Dropped time is gone: the next normal frame does not catch up.
        assert_eq!(s.advance(ms(16.7)).steps, 1);
        assert_eq!(s.total_steps(), 5);
    }
}
