//! Fixed-rate frame pacing that does not depend on the monitor refresh rate.

use std::time::{Duration, Instant};

pub const TARGET_FPS: u32 = 60;

pub struct Pacer {
    period: Duration,
    next: Instant,
}

impl Pacer {
    pub fn new(fps: u32, now: Instant) -> Self {
        let period = Duration::from_secs_f64(1.0 / f64::from(fps.max(1)));
        Self { period, next: now + period }
    }

    /// Another rate from the next deadline on.
    pub fn set_fps(&mut self, fps: u32) {
        self.period = Duration::from_secs_f64(1.0 / f64::from(fps.max(1)));
    }

    /// Moves the deadline one period on. If we fell behind, restart from `now`
    /// instead of bursting to catch up. Returns the deadline that was due.
    pub fn advance(&mut self, now: Instant) -> Instant {
        let due = self.next;
        self.next += self.period;
        if self.next < now {
            self.next = now + self.period;
        }
        due
    }

    /// Blocks until the next deadline: sleep for most of it, spin the last 1 ms.
    pub fn wait(&mut self) {
        const SPIN: Duration = Duration::from_millis(1);
        let due = self.next;
        let now = Instant::now();
        if due > now + SPIN {
            std::thread::sleep(due - now - SPIN);
        }
        while Instant::now() < due {
            std::hint::spin_loop();
        }
        self.advance(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadlines_step_by_period_and_resync_after_stall() {
        let t0 = Instant::now();
        let mut p = Pacer::new(60, t0);
        let period = p.period;
        assert_eq!(p.advance(t0 + period), t0 + period);
        assert_eq!(p.next, t0 + period * 2);
        // 1 s stall: next deadline restarts one period after "now", no burst.
        let late = t0 + Duration::from_secs(1);
        p.advance(late);
        assert_eq!(p.next, late + period);
    }
}
