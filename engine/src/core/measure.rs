//! Frame measurement: CPU scope timer, percentile math, allocation counter.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- scopes

#[derive(Clone, Copy, Debug)]
pub enum Scope {
    Frame,
    FenceWait,
    Acquire,
    Record,
    SubmitPresent,
}
pub const SCOPE_COUNT: usize = 5;

#[derive(Clone, Copy, Default)]
pub struct ScopeStat {
    pub count: u64,
    pub total_ns: u64,
    pub max_ns: u64,
}

/// Fixed-size scope accumulator. Never allocates.
#[derive(Default)]
pub struct Scopes {
    stats: [ScopeStat; SCOPE_COUNT],
    last_ns: [u64; SCOPE_COUNT],
}

impl Scopes {
    pub fn begin(&self) -> Instant {
        Instant::now()
    }

    pub fn end(&mut self, scope: Scope, start: Instant) {
        self.record(scope, start.elapsed());
    }

    pub fn record(&mut self, scope: Scope, d: Duration) {
        let ns = d.as_nanos().min(u64::MAX as u128) as u64;
        let i = scope as usize;
        let s = &mut self.stats[i];
        s.count += 1;
        s.total_ns += ns;
        s.max_ns = s.max_ns.max(ns);
        self.last_ns[i] = ns;
    }

    pub fn stat(&self, scope: Scope) -> ScopeStat {
        self.stats[scope as usize]
    }

    /// Duration of the most recent completion of `scope`, in ms.
    pub fn last_ms(&self, scope: Scope) -> f64 {
        self.last_ns[scope as usize] as f64 / 1e6
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

// ----------------------------------------------------------- thread time

/// CPU time used by the calling thread, in ms. Unlike wall time it does not count waiting or preemption.
/// `None` where it is not available (only Linux so far). Never allocates.
pub fn thread_cpu_ms() -> Option<f64> {
    #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
    {
        #[repr(C)]
        struct Timespec {
            seconds: i64,
            nanos: i64,
        }
        unsafe extern "C" {
            fn clock_gettime(clock: i32, out: *mut Timespec) -> i32;
        }
        let mut t = Timespec { seconds: 0, nanos: 0 };
        // SAFETY: CLOCK_THREAD_CPUTIME_ID (3) writes one timespec into the valid struct given.
        let ok = unsafe { clock_gettime(3, &mut t) } == 0;
        ok.then_some(t.seconds as f64 * 1e3 + t.nanos as f64 / 1e6)
    }
    #[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
    None
}

// ----------------------------------------------------------- percentiles

pub fn mean(v: &[f64]) -> f64 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

pub fn max(v: &[f64]) -> f64 {
    v.iter().copied().fold(0.0, f64::max)
}

/// Nearest-rank percentile of `sorted` (ascending), `p` in 0..=100.
pub fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p / 100.0 * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

pub fn percentile(v: &[f64], p: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    percentile_sorted(&s, p)
}

// ----------------------------------------------------- allocation counter

thread_local! {
    // const-init, no destructor: safe to touch from inside the allocator.
    static IN_SECTION: Cell<bool> = const { Cell::new(false) };
    static SECTION_ALLOCS: Cell<u64> = const { Cell::new(0) };
}

/// Counts Rust-side allocations made by the thread that opened a section.
/// Install with `#[global_allocator]` only in binaries that measure.
/// Allocations made by C code (drivers, layers) bypass it.
pub struct CountingAlloc;

fn count() {
    if IN_SECTION.try_with(Cell::get).unwrap_or(false) {
        let _ = SECTION_ALLOCS.try_with(|c| c.set(c.get() + 1));
    }
}

// SAFETY: delegates every call to `System`; counting only touches thread-local Cells.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count();
        // SAFETY: caller upholds GlobalAlloc contract.
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        count();
        // SAFETY: caller upholds GlobalAlloc contract.
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        count();
        // SAFETY: caller upholds GlobalAlloc contract.
        unsafe { System.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: caller upholds GlobalAlloc contract.
        unsafe { System.dealloc(p, l) }
    }
}

/// Starts counting on the current thread and clears the counter.
pub fn section_begin() {
    SECTION_ALLOCS.with(|c| c.set(0));
    IN_SECTION.with(|s| s.set(true));
}

/// Stops counting and returns allocations seen since `section_begin`.
pub fn section_end() -> u64 {
    IN_SECTION.with(|s| s.set(false));
    SECTION_ALLOCS.with(Cell::get)
}

#[cfg(test)]
#[global_allocator]
static TEST_ALLOC: CountingAlloc = CountingAlloc;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_nearest_rank() {
        let v: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(percentile(&v, 99.0), 99.0);
        assert_eq!(percentile(&v, 100.0), 100.0);
        assert_eq!(percentile(&v, 50.0), 50.0);
        assert_eq!(percentile(&[5.0], 99.0), 5.0);
        assert_eq!(percentile(&[], 99.0), 0.0);
        // unsorted input
        assert_eq!(percentile(&[9.0, 1.0, 5.0], 100.0), 9.0);
    }

    #[test]
    fn scope_accumulates() {
        let mut s = Scopes::default();
        s.record(Scope::Acquire, Duration::from_millis(2));
        s.record(Scope::Acquire, Duration::from_millis(4));
        let st = s.stat(Scope::Acquire);
        assert_eq!((st.count, st.total_ns, st.max_ns), (2, 6_000_000, 4_000_000));
        assert_eq!(s.last_ms(Scope::Acquire), 4.0);
        assert_eq!(s.stat(Scope::Frame).count, 0);
    }

    #[test]
    fn counter_counts_only_inside_section() {
        let _outside = Box::new(1u64);
        section_begin();
        let v = vec![0u8; 64];
        let b = Box::new(7u32);
        let n = section_end();
        assert_eq!(n, 2);
        drop((v, b));
        let _after = Box::new(2u64);
        section_begin();
        assert_eq!(section_end(), 0);
    }
}
