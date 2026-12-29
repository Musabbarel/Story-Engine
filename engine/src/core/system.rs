//! Gameplay system registration, deterministic scheduling, timing and `budgets.ron` overrides.
//!
//! Every system declares a mandatory [`SystemSpec`] with all five fields (`name`, `budget_us`,
//! `rate`, `capacity`, `when_full`). [`SystemSpec`] intentionally has no `Default` implementation,
//! so omitting any field fails at compile time.
//!
//! ```
//! use angine_engine::core::pool::WhenFull;
//! use angine_engine::core::system::{Rate, StepContext, System, SystemSpec};
//!
//! struct Counter;
//! impl System<u32> for Counter {
//!     const SPEC: SystemSpec = SystemSpec {
//!         name: "counter",
//!         budget_us: 50,
//!         rate: Rate::EveryStep,
//!         capacity: 1,
//!         when_full: WhenFull::Reject,
//!     };
//!     fn run(&mut self, world: &mut u32, _ctx: StepContext) {
//!         *world += 1;
//!     }
//! }
//! ```
//!
//! Omitting `name` is a compile error:
//! ```compile_fail
//! use angine_engine::core::pool::WhenFull;
//! use angine_engine::core::system::{Rate, SystemSpec};
//! let _ = SystemSpec {
//!     budget_us: 50,
//!     rate: Rate::EveryStep,
//!     capacity: 1,
//!     when_full: WhenFull::Reject,
//! };
//! ```
//!
//! Omitting `budget_us` is a compile error:
//! ```compile_fail
//! use angine_engine::core::pool::WhenFull;
//! use angine_engine::core::system::{Rate, SystemSpec};
//! let _ = SystemSpec {
//!     name: "counter",
//!     rate: Rate::EveryStep,
//!     capacity: 1,
//!     when_full: WhenFull::Reject,
//! };
//! ```
//!
//! Omitting `rate` is a compile error:
//! ```compile_fail
//! use angine_engine::core::pool::WhenFull;
//! use angine_engine::core::system::SystemSpec;
//! let _ = SystemSpec {
//!     name: "counter",
//!     budget_us: 50,
//!     capacity: 1,
//!     when_full: WhenFull::Reject,
//! };
//! ```
//!
//! Omitting `capacity` is a compile error:
//! ```compile_fail
//! use angine_engine::core::pool::WhenFull;
//! use angine_engine::core::system::{Rate, SystemSpec};
//! let _ = SystemSpec {
//!     name: "counter",
//!     budget_us: 50,
//!     rate: Rate::EveryStep,
//!     when_full: WhenFull::Reject,
//! };
//! ```
//!
//! Omitting `when_full` is a compile error:
//! ```compile_fail
//! use angine_engine::core::system::{Rate, SystemSpec};
//! let _ = SystemSpec {
//!     name: "counter",
//!     budget_us: 50,
//!     rate: Rate::EveryStep,
//!     capacity: 1,
//! };
//! ```
//!
//! `..Default::default()` is rejected because `SystemSpec` does not implement `Default`:
//! ```compile_fail
//! use angine_engine::core::system::SystemSpec;
//! let _ = SystemSpec { name: "counter", ..Default::default() };
//! ```
//!
//! Implementing [`System`] without `const SPEC` is a compile error:
//! ```compile_fail
//! use angine_engine::core::system::{StepContext, System};
//! struct Bad;
//! impl System<u32> for Bad {
//!     fn run(&mut self, world: &mut u32, _ctx: StepContext) {
//!         *world += 1;
//!     }
//! }
//! ```

use std::fmt::{self, Write as _};
use std::fs;
use std::path::Path;
use std::time::Instant;

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Visitor};

use crate::core::error::{self, AngineError};
use crate::core::event::{EventQueue, Subscriber};
use crate::core::pool::WhenFull;
use crate::core::step::STEP_HZ;

/// Fixed ring-buffer length used to compute per-system `p99_us` without heap allocation.
pub const TIMING_WINDOW: usize = 256;

const STEP_DT: f32 = 1.0 / STEP_HZ as f32;

/// How often a system runs relative to the 60 Hz fixed step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rate {
    /// Runs on every 60 Hz step. Use only when lower rates or events are insufficient.
    EveryStep,
    /// Runs `n` times per second on average (`1..=60`), automatically staggered across steps.
    Hz(u32),
    /// Runs only when the system's bound [`EventQueue`] has unread events for it.
    Event,
}

impl fmt::Display for Rate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EveryStep => f.write_str("EveryStep"),
            Self::Hz(n) => write!(f, "Hz({n})"),
            Self::Event => f.write_str("Event"),
        }
    }
}

/// Mandatory metadata declared by every system. Intentionally has no `Default` impl.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemSpec {
    pub name: &'static str,
    pub budget_us: u32,
    pub rate: Rate,
    pub capacity: usize,
    pub when_full: WhenFull,
}

/// Timing and step information passed to a running system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepContext {
    /// Zero-based 60 Hz simulation step index.
    pub step: u64,
    /// Simulated seconds elapsed since this system last ran (`1/60` for `EveryStep`).
    pub dt: f32,
    /// Duration of a single 60 Hz step (`1.0 / 60.0` s).
    pub step_dt: f32,
}

/// Periodic gameplay system (`Rate::EveryStep` or `Rate::Hz(1..=60)`).
pub trait System<W> {
    const SPEC: SystemSpec;
    fn run(&mut self, world: &mut W, ctx: StepContext);
}

/// Event-driven gameplay system (`Rate::Event`), bound to a typed [`EventQueue<E>`] in `W`.
pub trait EventSystem<W, E> {
    const SPEC: SystemSpec;
    fn queue(world: &W) -> &EventQueue<E>;
    fn queue_mut(world: &mut W) -> &mut EventQueue<E>;
    fn run(&mut self, world: &mut W, sub: Subscriber<E>, ctx: StepContext);
}

/// Snapshot of fixed-storage measurements for one registered system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemTiming {
    pub name: &'static str,
    pub rate: Rate,
    pub declared_budget_us: u32,
    pub budget_us: u32,
    pub run_count: u64,
    pub over_budget_count: u64,
    pub last_us: f64,
    pub mean_us: f64,
    /// Nearest-rank p99 over the most recent [`TIMING_WINDOW`] runs.
    pub p99_us: f64,
    /// All-time maximum run duration across all runs since registration (or `reset_timings`).
    pub max_us: f64,
}

/// Difference between a system's declared `SPEC.budget_us` and its effective `budgets.ron` value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BudgetDeviation {
    pub name: &'static str,
    pub declared_us: u32,
    pub effective_us: u32,
}

impl BudgetDeviation {
    /// Signed change in microseconds (`effective_us - declared_us`).
    pub fn delta_us(&self) -> i64 {
        i64::from(self.effective_us) - i64::from(self.declared_us)
    }

    /// `true` when `budgets.ron` raised the system's budget above its declared default.
    pub fn is_raised(&self) -> bool {
        self.effective_us > self.declared_us
    }
}

trait Runner<W> {
    fn has_work(&mut self, world: &W) -> bool;
    fn run(&mut self, world: &mut W, ctx: StepContext);
    fn post_run(&mut self, world: &mut W);
}

struct PeriodicRunner<S> {
    system: S,
}

impl<W, S: System<W>> Runner<W> for PeriodicRunner<S> {
    fn has_work(&mut self, _world: &W) -> bool {
        true
    }

    fn run(&mut self, world: &mut W, ctx: StepContext) {
        self.system.run(world, ctx);
    }

    fn post_run(&mut self, _world: &mut W) {}
}

struct EventRunner<S, E> {
    system: S,
    sub: Subscriber<E>,
    end_seq: u64,
}

impl<W, E, S: EventSystem<W, E>> Runner<W> for EventRunner<S, E> {
    fn has_work(&mut self, world: &W) -> bool {
        let q = S::queue(world);
        let pending = q.has_pending(self.sub);
        if pending {
            self.end_seq = q.next_seq();
        }
        pending
    }

    fn run(&mut self, world: &mut W, ctx: StepContext) {
        self.system.run(world, self.sub, ctx);
    }

    fn post_run(&mut self, world: &mut W) {
        S::queue_mut(world).consume_until(self.sub, self.end_seq);
    }
}

enum Schedule {
    EveryStep,
    Hz { rate: u32, acc: u32 },
    Event,
}

struct FixedStats {
    run_count: u64,
    over_budget_count: u64,
    last_ns: u64,
    total_ns: u64,
    max_ns: u64,
    samples_ns: [u64; TIMING_WINDOW],
}

impl Default for FixedStats {
    fn default() -> Self {
        Self { run_count: 0, over_budget_count: 0, last_ns: 0, total_ns: 0, max_ns: 0, samples_ns: [0; TIMING_WINDOW] }
    }
}

impl FixedStats {
    #[inline]
    fn record(&mut self, ns: u64, budget_ns: u64) {
        let idx = (self.run_count as usize) & (TIMING_WINDOW - 1);
        self.samples_ns[idx] = ns;
        self.run_count += 1;
        self.last_ns = ns;
        self.total_ns = self.total_ns.saturating_add(ns);
        if ns > self.max_ns {
            self.max_ns = ns;
        }
        if ns > budget_ns {
            self.over_budget_count += 1;
        }
    }

    fn p99_ns(&self) -> u64 {
        let len = (self.run_count as usize).min(TIMING_WINDOW);
        if len == 0 {
            return 0;
        }
        let mut buf = [0u64; TIMING_WINDOW];
        buf[..len].copy_from_slice(&self.samples_ns[..len]);
        buf[..len].sort_unstable();
        let rank = (99 * len).div_ceil(100);
        buf[rank.clamp(1, len) - 1]
    }
}

struct SystemEntry<W> {
    spec: SystemSpec,
    effective_budget_us: u32,
    budget_ns: u64,
    schedule: Schedule,
    steps_since_run: u32,
    stats: FixedStats,
    runner: Box<dyn Runner<W>>,
}

impl<W> SystemEntry<W> {
    fn timing(&self) -> SystemTiming {
        let mean_ns =
            if self.stats.run_count == 0 { 0.0 } else { self.stats.total_ns as f64 / self.stats.run_count as f64 };
        SystemTiming {
            name: self.spec.name,
            rate: self.spec.rate,
            declared_budget_us: self.spec.budget_us,
            budget_us: self.effective_budget_us,
            run_count: self.stats.run_count,
            over_budget_count: self.stats.over_budget_count,
            last_us: self.stats.last_ns as f64 / 1_000.0,
            mean_us: mean_ns / 1_000.0,
            p99_us: self.stats.p99_ns() as f64 / 1_000.0,
            max_us: self.stats.max_ns as f64 / 1_000.0,
        }
    }
}

/// Deterministic registration-order system scheduler for state `W`.
pub struct Scheduler<W> {
    entries: Vec<SystemEntry<W>>,
    step_loads: [u32; STEP_HZ as usize],
    step_count: u64,
}

impl<W> Default for Scheduler<W> {
    fn default() -> Self {
        Self::new()
    }
}

impl<W> Scheduler<W> {
    pub fn new() -> Self {
        Self { entries: Vec::new(), step_loads: [0; STEP_HZ as usize], step_count: 0 }
    }

    pub fn system_count(&self) -> usize {
        self.entries.len()
    }

    /// Restore a game whose systems all run once per step. Timing samples start fresh.
    pub fn restore_every_step(&mut self, steps: u64) -> bool {
        if steps > i64::MAX as u64 || self.entries.iter().any(|e| !matches!(e.schedule, Schedule::EveryStep)) {
            return false;
        }
        self.step_count = steps;
        self.reset_timings();
        true
    }

    pub fn step_count(&self) -> u64 {
        self.step_count
    }

    /// Registers an `EveryStep` or `Hz(1..=60)` system in deterministic registration order.
    pub fn add_system<S: System<W> + 'static>(&mut self, system: S) -> Result<(), AngineError> {
        let spec = S::SPEC;
        self.validate_common(&spec)?;
        let schedule = match spec.rate {
            Rate::EveryStep => Schedule::EveryStep,
            Rate::Hz(n) if (1..=STEP_HZ).contains(&n) => {
                let acc = pick_stagger_acc(n, &mut self.step_loads);
                Schedule::Hz { rate: n, acc }
            }
            Rate::Hz(n) => {
                return Err(AngineError::new(
                    error::SYSTEM_RATE_INVALID,
                    spec.name,
                    format!("Hz({n})"),
                    format!("Hz(1..={STEP_HZ})"),
                ));
            }
            Rate::Event => {
                return Err(AngineError::new(
                    error::SYSTEM_RATE_INVALID,
                    spec.name,
                    "Rate::Event on add_system",
                    "Rate::EveryStep or Rate::Hz(1..=60), or register with add_event_system",
                ));
            }
        };
        self.push_entry(spec, schedule, Box::new(PeriodicRunner { system }));
        Ok(())
    }

    /// Registers a `Rate::Event` system and subscribes it to its typed [`EventQueue`] in `world`.
    pub fn add_event_system<E: 'static, S: EventSystem<W, E> + 'static>(
        &mut self,
        world: &mut W,
        system: S,
    ) -> Result<Subscriber<E>, AngineError> {
        let spec = S::SPEC;
        self.validate_common(&spec)?;
        if spec.rate != Rate::Event {
            return Err(AngineError::new(
                error::SYSTEM_RATE_INVALID,
                spec.name,
                format!("{}", spec.rate),
                "Rate::Event",
            ));
        }
        let queue_cap = S::queue(world).capacity();
        if queue_cap == 0 {
            return Err(AngineError::new(
                error::SYSTEM_SPEC_INVALID,
                spec.name,
                "event queue capacity 0",
                "capacity >= 1",
            ));
        }
        let sub = S::queue_mut(world).subscribe();
        self.push_entry(spec, Schedule::Event, Box::new(EventRunner { system, sub, end_seq: 0 }));
        Ok(sub)
    }

    /// Applies an optional `budgets.ron` file (`None` keeps all declared defaults).
    pub fn apply_budgets(&mut self, path: Option<&Path>) -> Result<(), AngineError> {
        match path {
            None => Ok(()),
            Some(p) => self.load_budgets_file(p),
        }
    }

    /// Reads and applies `budgets.ron` overrides from `path`.
    pub fn load_budgets_file(&mut self, path: &Path) -> Result<(), AngineError> {
        let display = path.display().to_string();
        let text = fs::read_to_string(path).map_err(|e| {
            AngineError::new(error::BUDGET_FILE_UNREADABLE, &display, e.to_string(), "readable budgets.ron file")
        })?;
        self.load_budgets_str(&text, &display)
    }

    /// Parses and applies `budgets.ron` overrides from `ron_text` atomically.
    ///
    /// Format: `{ "system_name": 250, "other_system": 80 }`.
    pub fn load_budgets_str(&mut self, ron_text: &str, source: &str) -> Result<(), AngineError> {
        let parsed: BudgetFile = ron::from_str(ron_text).map_err(|e| {
            AngineError::new(
                error::BUDGET_FILE_INVALID,
                source,
                e.to_string(),
                "RON map `{ \"system_name\": budget_us }`",
            )
        })?;

        let mut resolved = Vec::with_capacity(parsed.0.len());
        for (name, raw_us) in &parsed.0 {
            let Some(idx) = self.entries.iter().position(|e| e.spec.name == name) else {
                let known = if self.entries.is_empty() {
                    "<no registered systems>".to_string()
                } else {
                    self.entries.iter().map(|e| e.spec.name).collect::<Vec<_>>().join(", ")
                };
                return Err(AngineError::new(
                    error::BUDGET_UNKNOWN_SYSTEM,
                    source,
                    format!("`{name}`"),
                    format!("one of: {known}"),
                ));
            };
            if *raw_us < 1 || *raw_us > i64::from(u32::MAX) {
                return Err(AngineError::new(
                    error::BUDGET_VALUE_INVALID,
                    format!("{source}:{name}"),
                    format!("{raw_us}"),
                    format!("integer in 1..={}", u32::MAX),
                ));
            }
            resolved.push((idx, *raw_us as u32));
        }

        for entry in &mut self.entries {
            entry.effective_budget_us = entry.spec.budget_us;
            entry.budget_ns = u64::from(entry.spec.budget_us) * 1_000;
        }
        for (idx, us) in resolved {
            let entry = &mut self.entries[idx];
            entry.effective_budget_us = us;
            entry.budget_ns = u64::from(us) * 1_000;
        }
        Ok(())
    }

    /// Runs one 60 Hz simulation step in strict registration order. Never allocates on the heap.
    ///
    /// Over-budget systems are counted and reported; game execution is never skipped or altered.
    pub fn step(&mut self, world: &mut W) {
        let step = self.step_count;
        for entry in &mut self.entries {
            entry.steps_since_run += 1;
            let due = match &mut entry.schedule {
                Schedule::EveryStep => true,
                Schedule::Hz { rate, acc } => {
                    *acc += *rate;
                    if *acc >= STEP_HZ {
                        *acc -= STEP_HZ;
                        true
                    } else {
                        false
                    }
                }
                Schedule::Event => entry.runner.has_work(world),
            };
            if !due {
                continue;
            }
            let dt = entry.steps_since_run as f32 * STEP_DT;
            entry.steps_since_run = 0;
            let ctx = StepContext { step, dt, step_dt: STEP_DT };

            let start = Instant::now();
            entry.runner.run(world, ctx);
            let ns = start.elapsed().as_nanos().min(u64::MAX as u128) as u64;
            entry.stats.record(ns, entry.budget_ns);
            entry.runner.post_run(world);
        }
        self.step_count += 1;
    }

    /// Zero-allocation lookup of system timing by registration index.
    pub fn timing(&self, index: usize) -> Option<SystemTiming> {
        self.entries.get(index).map(SystemEntry::timing)
    }

    /// Zero-allocation lookup of system timing by `SystemSpec::name`.
    pub fn timing_by_name(&self, name: &str) -> Option<SystemTiming> {
        self.entries.iter().find(|e| e.spec.name == name).map(SystemEntry::timing)
    }

    /// Zero-allocation iterator over timings in registration order.
    pub fn timings(&self) -> impl Iterator<Item = SystemTiming> + '_ {
        self.entries.iter().map(SystemEntry::timing)
    }

    /// Clears timing accumulators (e.g. after warm-up frames) without altering schedule phases.
    pub fn reset_timings(&mut self) {
        for entry in &mut self.entries {
            entry.stats = FixedStats::default();
        }
    }

    /// Zero-allocation iterator over every system whose effective budget differs from `SPEC.budget_us`.
    pub fn iter_budget_deviations(&self) -> impl Iterator<Item = BudgetDeviation> + '_ {
        self.entries.iter().filter(|e| e.effective_budget_us != e.spec.budget_us).map(|e| BudgetDeviation {
            name: e.spec.name,
            declared_us: e.spec.budget_us,
            effective_us: e.effective_budget_us,
        })
    }

    /// Lists every deviation from declared `SPEC.budget_us` in registration order.
    pub fn budget_deviations(&self) -> Vec<BudgetDeviation> {
        self.iter_budget_deviations().collect()
    }

    /// Formats a plain-text timing and budget-deviation report for agents and CLI tools.
    pub fn format_report(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "steps: {}", self.step_count);
        let _ = writeln!(
            out,
            "{:<18} {:<10} {:>8} {:>6} {:>9} {:>9} {:>9} {:>9} {:>9}",
            "system", "rate", "runs", "over", "budget_us", "last_us", "mean_us", "p99_us", "max_us"
        );
        for t in self.timings() {
            let rate = t.rate.to_string();
            let _ = writeln!(
                out,
                "{:<18} {:<10} {:>8} {:>6} {:>9} {:>9.2} {:>9.2} {:>9.2} {:>9.2}",
                t.name, rate, t.run_count, t.over_budget_count, t.budget_us, t.last_us, t.mean_us, t.p99_us, t.max_us
            );
        }
        let devs = self.budget_deviations();
        if !devs.is_empty() {
            let _ = writeln!(out, "budget deviations ({}):", devs.len());
            for d in devs {
                let sign = if d.delta_us() >= 0 { "+" } else { "" };
                let _ = writeln!(
                    out,
                    "  {}: declared {} us -> effective {} us ({}{} us)",
                    d.name,
                    d.declared_us,
                    d.effective_us,
                    sign,
                    d.delta_us()
                );
            }
        }
        out
    }

    fn validate_common(&self, spec: &SystemSpec) -> Result<(), AngineError> {
        if spec.name.trim().is_empty() {
            return Err(AngineError::new(
                error::SYSTEM_SPEC_INVALID,
                "<unnamed>",
                format!("name `{}`", spec.name),
                "non-empty system name",
            ));
        }
        if spec.budget_us == 0 {
            return Err(AngineError::new(error::SYSTEM_SPEC_INVALID, spec.name, "budget_us = 0", "integer >= 1"));
        }
        if self.entries.iter().any(|e| e.spec.name == spec.name) {
            return Err(AngineError::new(
                error::SYSTEM_NAME_DUPLICATE,
                spec.name,
                format!("duplicate `{}`", spec.name),
                "unique system name per scheduler",
            ));
        }
        Ok(())
    }

    fn push_entry(&mut self, spec: SystemSpec, schedule: Schedule, runner: Box<dyn Runner<W>>) {
        self.entries.push(SystemEntry {
            spec,
            effective_budget_us: spec.budget_us,
            budget_ns: u64::from(spec.budget_us) * 1_000,
            schedule,
            steps_since_run: 0,
            stats: FixedStats::default(),
            runner,
        });
    }
}

/// Chooses an initial Bresenham accumulator in `0..STEP_HZ` that minimizes peak and total
/// overlap with already registered `Hz` systems across the exact 60-step period.
fn pick_stagger_acc(rate: u32, step_loads: &mut [u32; STEP_HZ as usize]) -> u32 {
    let mut best_acc = STEP_HZ - rate;
    let mut best_score = (u32::MAX, u32::MAX);

    for candidate in (0..STEP_HZ).rev() {
        let mut acc = candidate;
        let mut peak_on_hits = 0u32;
        let mut sum_on_hits = 0u32;
        for &load in step_loads.iter() {
            acc += rate;
            if acc >= STEP_HZ {
                acc -= STEP_HZ;
                peak_on_hits = peak_on_hits.max(load);
                sum_on_hits += load;
            }
        }
        let score = (peak_on_hits, sum_on_hits);
        if score < best_score {
            best_score = score;
            best_acc = candidate;
        }
    }

    let mut acc = best_acc;
    for load in step_loads.iter_mut() {
        acc += rate;
        if acc >= STEP_HZ {
            acc -= STEP_HZ;
            *load += 1;
        }
    }
    best_acc
}

struct BudgetFile(Vec<(String, i64)>);

impl<'de> Deserialize<'de> for BudgetFile {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MapVisitor;

        impl<'de> Visitor<'de> for MapVisitor {
            type Value = BudgetFile;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map of system names to integer microsecond budgets")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut access: M) -> Result<Self::Value, M::Error> {
                let mut entries: Vec<(String, i64)> = Vec::with_capacity(access.size_hint().unwrap_or(0));
                while let Some((key, val)) = access.next_entry::<String, i64>()? {
                    if entries.iter().any(|(k, _)| k == &key) {
                        return Err(de::Error::custom(format!("duplicate system `{key}` in budgets map")));
                    }
                    entries.push((key, val));
                }
                Ok(BudgetFile(entries))
            }
        }

        deserializer.deserialize_map(MapVisitor)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::core::event::PushOutcome;
    use crate::core::measure;

    #[test]
    fn registration_order_is_deterministic() {
        struct World {
            trace: Vec<(&'static str, u64)>,
            ping: EventQueue<u32>,
        }

        struct First;
        impl System<World> for First {
            const SPEC: SystemSpec = SystemSpec {
                name: "first",
                budget_us: 50,
                rate: Rate::EveryStep,
                capacity: 1,
                when_full: WhenFull::Reject,
            };
            fn run(&mut self, world: &mut World, ctx: StepContext) {
                world.trace.push(("first", ctx.step));
                if ctx.step == 1 {
                    world.ping.push(1);
                }
            }
        }

        struct OnPing;
        impl EventSystem<World, u32> for OnPing {
            const SPEC: SystemSpec = SystemSpec {
                name: "on_ping",
                budget_us: 50,
                rate: Rate::Event,
                capacity: 4,
                when_full: WhenFull::Reject,
            };
            fn queue(w: &World) -> &EventQueue<u32> {
                &w.ping
            }
            fn queue_mut(w: &mut World) -> &mut EventQueue<u32> {
                &mut w.ping
            }
            fn run(&mut self, world: &mut World, sub: Subscriber<u32>, ctx: StepContext) {
                for _ in world.ping.read(sub) {
                    world.trace.push(("on_ping", ctx.step));
                }
            }
        }

        struct Last;
        impl System<World> for Last {
            const SPEC: SystemSpec = SystemSpec {
                name: "last",
                budget_us: 50,
                rate: Rate::EveryStep,
                capacity: 1,
                when_full: WhenFull::Reject,
            };
            fn run(&mut self, world: &mut World, ctx: StepContext) {
                world.trace.push(("last", ctx.step));
            }
        }

        let run_once = || {
            let mut world = World { trace: Vec::new(), ping: EventQueue::from_spec(&OnPing::SPEC) };
            let mut sched = Scheduler::new();
            sched.add_system(First).unwrap();
            sched.add_event_system(&mut world, OnPing).unwrap();
            sched.add_system(Last).unwrap();
            for _ in 0..3 {
                sched.step(&mut world);
            }
            (world.trace, sched.timing_by_name("on_ping").unwrap().run_count)
        };

        let (trace_a, runs_a) = run_once();
        let (trace_b, runs_b) = run_once();
        assert_eq!(trace_a, trace_b);
        assert_eq!(runs_a, 1);
        assert_eq!(runs_b, 1);
        assert_eq!(
            trace_a,
            vec![("first", 0), ("last", 0), ("first", 1), ("on_ping", 1), ("last", 1), ("first", 2), ("last", 2),]
        );
    }

    #[test]
    fn six_ten_hz_systems_stagger_across_all_six_steps() {
        struct TenHz<const ID: usize>;
        impl<const ID: usize> System<[u32; 60]> for TenHz<ID> {
            const SPEC: SystemSpec = SystemSpec {
                name: match ID {
                    0 => "hz10_0",
                    1 => "hz10_1",
                    2 => "hz10_2",
                    3 => "hz10_3",
                    4 => "hz10_4",
                    _ => "hz10_5",
                },
                budget_us: 100,
                rate: Rate::Hz(10),
                capacity: 1,
                when_full: WhenFull::Skip,
            };
            fn run(&mut self, hits_per_step: &mut [u32; 60], ctx: StepContext) {
                hits_per_step[ctx.step as usize] += 1;
            }
        }

        let mut hits = [0u32; 60];
        let mut sched = Scheduler::new();
        sched.add_system(TenHz::<0>).unwrap();
        sched.add_system(TenHz::<1>).unwrap();
        sched.add_system(TenHz::<2>).unwrap();
        sched.add_system(TenHz::<3>).unwrap();
        sched.add_system(TenHz::<4>).unwrap();
        sched.add_system(TenHz::<5>).unwrap();

        for _ in 0..60 {
            sched.step(&mut hits);
        }
        // Every single step in the 60-step cycle runs exactly one of the six 10 Hz systems.
        assert!(hits.iter().all(|&c| c == 1), "uneven stagger: {hits:?}");
        for t in sched.timings() {
            assert_eq!(t.run_count, 10);
        }
    }

    #[test]
    fn seven_hz_over_6000_steps_averages_exact_rate() {
        struct SevenHz<const ID: usize>;
        impl<const ID: usize> System<f32> for SevenHz<ID> {
            const SPEC: SystemSpec = SystemSpec {
                name: if ID == 0 { "hz7_a" } else { "hz7_b" },
                budget_us: 100,
                rate: Rate::Hz(7),
                capacity: 1,
                when_full: WhenFull::Skip,
            };
            fn run(&mut self, elapsed_sum: &mut f32, ctx: StepContext) {
                if ID == 0 {
                    *elapsed_sum += ctx.dt;
                }
            }
        }

        let mut elapsed = 0.0f32;
        let mut sched = Scheduler::new();
        sched.add_system(SevenHz::<0>).unwrap();
        sched.add_system(SevenHz::<1>).unwrap();

        for _ in 0..6000 {
            sched.step(&mut elapsed);
        }
        // 6000 steps at 60 Hz = 100.0 s -> 7 Hz must run 700 times.
        assert_eq!(sched.timing_by_name("hz7_a").unwrap().run_count, 700);
        assert_eq!(sched.timing_by_name("hz7_b").unwrap().run_count, 700);
        // 6000 steps = 100 s; trailing steps after final run are < 9 steps (0.15 s).
        assert!((elapsed - 100.0).abs() < 0.2, "elapsed={elapsed}");
    }

    #[test]
    fn invalid_rates_and_specs_return_coded_errors() {
        struct BadZeroHz;
        impl System<()> for BadZeroHz {
            const SPEC: SystemSpec = SystemSpec {
                name: "zero_hz",
                budget_us: 50,
                rate: Rate::Hz(0),
                capacity: 1,
                when_full: WhenFull::Skip,
            };
            fn run(&mut self, _: &mut (), _: StepContext) {}
        }

        struct BadHighHz;
        impl System<()> for BadHighHz {
            const SPEC: SystemSpec = SystemSpec {
                name: "high_hz",
                budget_us: 50,
                rate: Rate::Hz(61),
                capacity: 1,
                when_full: WhenFull::Skip,
            };
            fn run(&mut self, _: &mut (), _: StepContext) {}
        }

        struct EmptyName;
        impl System<()> for EmptyName {
            const SPEC: SystemSpec =
                SystemSpec { name: "  ", budget_us: 50, rate: Rate::EveryStep, capacity: 1, when_full: WhenFull::Skip };
            fn run(&mut self, _: &mut (), _: StepContext) {}
        }

        struct ZeroBudget;
        impl System<()> for ZeroBudget {
            const SPEC: SystemSpec = SystemSpec {
                name: "zero_budget",
                budget_us: 0,
                rate: Rate::EveryStep,
                capacity: 1,
                when_full: WhenFull::Skip,
            };
            fn run(&mut self, _: &mut (), _: StepContext) {}
        }

        struct Good;
        impl System<()> for Good {
            const SPEC: SystemSpec = SystemSpec {
                name: "dup",
                budget_us: 50,
                rate: Rate::EveryStep,
                capacity: 1,
                when_full: WhenFull::Skip,
            };
            fn run(&mut self, _: &mut (), _: StepContext) {}
        }

        let mut sched = Scheduler::new();
        assert_eq!(sched.add_system(BadZeroHz).unwrap_err().info.code, "E0300");
        assert_eq!(sched.add_system(BadHighHz).unwrap_err().info.code, "E0300");
        assert_eq!(sched.add_system(EmptyName).unwrap_err().info.code, "E0301");
        assert_eq!(sched.add_system(ZeroBudget).unwrap_err().info.code, "E0301");
        sched.add_system(Good).unwrap();
        assert_eq!(sched.add_system(Good).unwrap_err().info.code, "E0302");
    }

    #[test]
    fn subscribers_before_and_after_producer_see_every_event_exactly_once() {
        struct World {
            events: EventQueue<u32>,
            early_seen: Vec<u32>,
            late_seen: Vec<u32>,
        }

        struct SubEarly;
        impl EventSystem<World, u32> for SubEarly {
            const SPEC: SystemSpec = SystemSpec {
                name: "sub_early",
                budget_us: 50,
                rate: Rate::Event,
                capacity: 8,
                when_full: WhenFull::Reject,
            };
            fn queue(w: &World) -> &EventQueue<u32> {
                &w.events
            }
            fn queue_mut(w: &mut World) -> &mut EventQueue<u32> {
                &mut w.events
            }
            fn run(&mut self, world: &mut World, sub: Subscriber<u32>, _ctx: StepContext) {
                for &ev in world.events.read(sub) {
                    world.early_seen.push(ev);
                }
            }
        }

        struct Producer;
        impl System<World> for Producer {
            const SPEC: SystemSpec = SystemSpec {
                name: "producer",
                budget_us: 50,
                rate: Rate::EveryStep,
                capacity: 1,
                when_full: WhenFull::Reject,
            };
            fn run(&mut self, world: &mut World, ctx: StepContext) {
                if ctx.step < 20 && ctx.step % 2 == 0 {
                    let base = (ctx.step as u32) * 10;
                    assert_eq!(world.events.push(base + 1), PushOutcome::Stored);
                    assert_eq!(world.events.push(base + 2), PushOutcome::Stored);
                }
            }
        }

        struct SubLate;
        impl EventSystem<World, u32> for SubLate {
            const SPEC: SystemSpec = SystemSpec {
                name: "sub_late",
                budget_us: 50,
                rate: Rate::Event,
                capacity: 8,
                when_full: WhenFull::Reject,
            };
            fn queue(w: &World) -> &EventQueue<u32> {
                &w.events
            }
            fn queue_mut(w: &mut World) -> &mut EventQueue<u32> {
                &mut w.events
            }
            fn run(&mut self, world: &mut World, sub: Subscriber<u32>, _ctx: StepContext) {
                for &ev in world.events.read(sub) {
                    world.late_seen.push(ev);
                }
            }
        }

        let mut world = World {
            // Queue capacity is only 4, proving slots retire every step across 21 total events.
            events: EventQueue::new(4, WhenFull::Reject),
            early_seen: Vec::new(),
            late_seen: Vec::new(),
        };
        // Pre-step event pushed before step 0.
        assert_eq!(world.events.push(999), PushOutcome::Stored);

        let mut sched = Scheduler::new();
        sched.add_event_system(&mut world, SubEarly).unwrap();
        sched.add_system(Producer).unwrap();
        sched.add_event_system(&mut world, SubLate).unwrap();

        for _ in 0..30 {
            sched.step(&mut world);
        }

        let mut expected = vec![999];
        for s in (0..20u32).step_by(2) {
            expected.push(s * 10 + 1);
            expected.push(s * 10 + 2);
        }
        assert_eq!(world.early_seen, expected);
        assert_eq!(world.late_seen, expected);
        assert_eq!(world.events.stats().dropped(), 0);
        // Steps 21..30 had an empty queue, so Event systems stopped running completely.
        assert_eq!(sched.timing_by_name("sub_early").unwrap().run_count, 11);
        assert_eq!(sched.timing_by_name("sub_late").unwrap().run_count, 10);
    }

    #[test]
    fn over_budget_is_counted_and_never_changes_behaviour() {
        struct SlowAdd<const BUDGET: u32>;
        impl<const BUDGET: u32> System<u64> for SlowAdd<BUDGET> {
            const SPEC: SystemSpec = SystemSpec {
                name: "slow_add",
                budget_us: BUDGET,
                rate: Rate::EveryStep,
                capacity: 1,
                when_full: WhenFull::Skip,
            };
            fn run(&mut self, state: &mut u64, ctx: StepContext) {
                let deadline = Instant::now() + Duration::from_micros(5);
                while Instant::now() < deadline {
                    std::hint::spin_loop();
                }
                *state = state.wrapping_mul(31).wrapping_add(ctx.step + 1);
            }
        }

        let mut tight_state = 0u64;
        let mut tight = Scheduler::new();
        tight.add_system(SlowAdd::<1>).unwrap();

        let mut roomy_state = 0u64;
        let mut roomy = Scheduler::new();
        roomy.add_system(SlowAdd::<500_000>).unwrap();

        for _ in 0..8 {
            tight.step(&mut tight_state);
            roomy.step(&mut roomy_state);
        }

        // Exact same game state whether over budget or under budget.
        assert_eq!(tight_state, roomy_state);
        let t = tight.timing_by_name("slow_add").unwrap();
        assert_eq!(t.run_count, 8);
        assert_eq!(t.over_budget_count, 8);
        assert!(t.last_us >= 1.0);
        assert!(t.mean_us >= 1.0);
        assert!(t.p99_us >= 1.0);
        assert!(t.max_us >= t.mean_us);
    }

    #[test]
    fn budgets_ron_overrides_deviations_and_error_codes() {
        struct SysA;
        impl System<()> for SysA {
            const SPEC: SystemSpec = SystemSpec {
                name: "door",
                budget_us: 50,
                rate: Rate::EveryStep,
                capacity: 16,
                when_full: WhenFull::Reject,
            };
            fn run(&mut self, _: &mut (), _: StepContext) {}
        }

        struct SysB;
        impl System<()> for SysB {
            const SPEC: SystemSpec = SystemSpec {
                name: "patrol",
                budget_us: 200,
                rate: Rate::Hz(10),
                capacity: 16,
                when_full: WhenFull::Reject,
            };
            fn run(&mut self, _: &mut (), _: StepContext) {}
        }

        struct SysC;
        impl System<()> for SysC {
            const SPEC: SystemSpec = SystemSpec {
                name: "ambience",
                budget_us: 80,
                rate: Rate::Hz(5),
                capacity: 4,
                when_full: WhenFull::Skip,
            };
            fn run(&mut self, _: &mut (), _: StepContext) {}
        }

        let mut sched = Scheduler::new();
        sched.add_system(SysA).unwrap();
        sched.add_system(SysB).unwrap();
        sched.add_system(SysC).unwrap();

        sched.apply_budgets(None).unwrap();
        assert!(sched.budget_deviations().is_empty());

        sched.load_budgets_str(r#"{ "door": 120, "patrol": 150, "ambience": 80 }"#, "budgets.ron").unwrap();
        let devs = sched.budget_deviations();
        assert_eq!(
            devs,
            vec![
                BudgetDeviation { name: "door", declared_us: 50, effective_us: 120 },
                BudgetDeviation { name: "patrol", declared_us: 200, effective_us: 150 },
            ]
        );
        assert!(devs[0].is_raised());
        assert_eq!(devs[0].delta_us(), 70);
        assert!(!devs[1].is_raised());
        assert_eq!(devs[1].delta_us(), -50);

        // Syntax / type / duplicate-key errors -> E0304, existing overrides stay intact.
        assert_eq!(sched.load_budgets_str("{ broken", "budgets.ron").unwrap_err().info.code, "E0304");
        assert_eq!(sched.load_budgets_str(r#"{ "door": "fast" }"#, "budgets.ron").unwrap_err().info.code, "E0304");
        assert_eq!(
            sched.load_budgets_str(r#"{ "door": 60, "door": 90 }"#, "budgets.ron").unwrap_err().info.code,
            "E0304"
        );

        // Unknown system name -> E0305, atomic (does not apply partial changes).
        assert_eq!(
            sched.load_budgets_str(r#"{ "door": 999, "ghost": 100 }"#, "budgets.ron").unwrap_err().info.code,
            "E0305"
        );
        assert_eq!(sched.timing_by_name("door").unwrap().budget_us, 120);

        // Zero, negative, or > u32::MAX budget -> E0306.
        assert_eq!(sched.load_budgets_str(r#"{ "door": 0 }"#, "budgets.ron").unwrap_err().info.code, "E0306");
        assert_eq!(sched.load_budgets_str(r#"{ "door": -10 }"#, "budgets.ron").unwrap_err().info.code, "E0306");
        assert_eq!(sched.load_budgets_str(r#"{ "door": 5000000000 }"#, "budgets.ron").unwrap_err().info.code, "E0306");

        // Missing file -> E0303.
        assert_eq!(
            sched.load_budgets_file(Path::new("/nonexistent/angine_missing_budgets.ron")).unwrap_err().info.code,
            "E0303"
        );
    }

    #[test]
    fn step_and_timing_queries_never_allocate() {
        struct World {
            signals: EventQueue<u32>,
            acc: u64,
        }

        struct TickSys;
        impl System<World> for TickSys {
            const SPEC: SystemSpec = SystemSpec {
                name: "tick",
                budget_us: 100,
                rate: Rate::EveryStep,
                capacity: 1,
                when_full: WhenFull::Skip,
            };
            fn run(&mut self, world: &mut World, ctx: StepContext) {
                world.acc = world.acc.wrapping_add(1);
                if ctx.step % 5 == 0 {
                    world.signals.push(ctx.step as u32);
                }
            }
        }

        struct PatrolSys;
        impl System<World> for PatrolSys {
            const SPEC: SystemSpec = SystemSpec {
                name: "patrol",
                budget_us: 100,
                rate: Rate::Hz(7),
                capacity: 8,
                when_full: WhenFull::Skip,
            };
            fn run(&mut self, world: &mut World, _ctx: StepContext) {
                world.acc = world.acc.wrapping_add(7);
            }
        }

        struct SignalSys;
        impl EventSystem<World, u32> for SignalSys {
            const SPEC: SystemSpec = SystemSpec {
                name: "signal",
                budget_us: 100,
                rate: Rate::Event,
                capacity: 16,
                when_full: WhenFull::RecycleOldest,
            };
            fn queue(w: &World) -> &EventQueue<u32> {
                &w.signals
            }
            fn queue_mut(w: &mut World) -> &mut EventQueue<u32> {
                &mut w.signals
            }
            fn run(&mut self, world: &mut World, sub: Subscriber<u32>, _ctx: StepContext) {
                for &v in world.signals.read(sub) {
                    world.acc = world.acc.wrapping_add(u64::from(v));
                }
            }
        }

        let mut world = World { signals: EventQueue::from_spec(&SignalSys::SPEC), acc: 0 };
        let mut sched = Scheduler::new();
        sched.add_system(TickSys).unwrap();
        sched.add_system(PatrolSys).unwrap();
        sched.add_event_system(&mut world, SignalSys).unwrap();
        sched.load_budgets_str(r#"{ "patrol": 140 }"#, "budgets.ron").unwrap();

        measure::section_begin();
        for _ in 0..600 {
            sched.step(&mut world);
        }
        for t in sched.timings() {
            std::hint::black_box(t);
        }
        for d in sched.iter_budget_deviations() {
            std::hint::black_box(d);
        }
        std::hint::black_box(sched.timing(0));
        std::hint::black_box(sched.timing_by_name("signal"));
        sched.reset_timings();
        sched.step(&mut world);
        let allocs = measure::section_end();

        assert_eq!(allocs, 0);
        assert!(world.acc > 0);
    }
}
