//! Independent stress and edge-case tests for angine-engine core (F1).

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use angine_engine::core::arena::{FrameArena, ZoneArena};
use angine_engine::core::event::{EventQueue, PushOutcome, Subscriber};
use angine_engine::core::input::{
    ActionMap, AxisBinding, Button, InputConfig, InputSampler, Key, MAX_ACTIONS, MAX_AXES, MouseButton, PadAxis,
    PadButton, RawEvent, Recorder, Replayer, StepInput,
};
use angine_engine::core::pool::{Handle, Pool, WhenFull};
use angine_engine::core::step::{FixedStep, MAX_STEPS_PER_FRAME, STEP_HZ};
use angine_engine::core::system::{EventSystem, Rate, Scheduler, StepContext, System, SystemSpec};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        assert_ne!(seed, 0);
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }

    fn next_f32_signed(&mut self) -> f32 {
        let u = (self.next_u64() >> 40) as f32 / ((1u64 << 24) as f32);
        u * 2.0 - 1.0
    }
}

struct Tracked {
    id: u64,
    drops: Rc<Cell<u64>>,
}

impl Drop for Tracked {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

// ============================================================================
// 1. POOL STRESS (1,000,000 ops per policy across capacities 0, 1, 7, 256)
// ============================================================================

fn run_pool_fuzz(policy: WhenFull, capacity: usize, ops: usize, seed: u64) {
    let mut rng = Rng::new(seed);
    let drops = Rc::new(Cell::new(0u64));
    let mut pool: Pool<Tracked> = Pool::new(capacity, policy);

    // Reference model: live items in exact spawn order (index 0 = oldest).
    let mut live: Vec<(Handle<Tracked>, u64)> = Vec::with_capacity(capacity.max(1));
    let mut stale: Vec<Handle<Tracked>> = Vec::with_capacity(256);
    let mut stale_cursor: usize = 0;

    let mut next_id: u64 = 1;
    let mut created: u64 = 0;
    let mut expected_recycled: u64 = 0;
    let mut expected_rejected: u64 = 0;
    let mut expected_peak: usize = 0;

    let push_stale = |stale: &mut Vec<Handle<Tracked>>, cursor: &mut usize, h: Handle<Tracked>| {
        if stale.len() < 256 {
            stale.push(h);
        } else {
            stale[*cursor] = h;
            *cursor = (*cursor + 1) & 255;
        }
    };

    for op_idx in 0..ops {
        let roll = rng.next_u64() % 100;
        if roll < 45 {
            // Spawn
            let id = next_id;
            next_id += 1;
            created += 1;
            let drops_before = drops.get();
            let res = pool.spawn(Tracked { id, drops: Rc::clone(&drops) });

            if capacity == 0 {
                assert!(res.is_none(), "cap=0 must return None");
                assert_eq!(drops.get(), drops_before + 1, "unplaced item must drop once");
                if policy == WhenFull::Reject {
                    expected_rejected += 1;
                }
            } else if live.len() == capacity {
                match policy {
                    WhenFull::RecycleOldest => {
                        let h = res.expect("RecycleOldest with cap>0 must succeed");
                        let (old_h, _old_id) = live.remove(0);
                        assert_eq!(drops.get(), drops_before + 1, "recycled oldest item must drop once");
                        assert!(pool.get(old_h).is_none(), "recycled handle must be stale");
                        assert!(!pool.contains(old_h));
                        push_stale(&mut stale, &mut stale_cursor, old_h);
                        live.push((h, id));
                        expected_recycled += 1;
                        assert_eq!(pool.get(h).map(|t| t.id), Some(id));
                    }
                    WhenFull::Skip => {
                        assert!(res.is_none());
                        assert_eq!(drops.get(), drops_before + 1);
                    }
                    WhenFull::Reject => {
                        assert!(res.is_none());
                        assert_eq!(drops.get(), drops_before + 1);
                        expected_rejected += 1;
                    }
                }
            } else {
                let h = res.expect("non-full pool must spawn");
                assert_eq!(drops.get(), drops_before);
                live.push((h, id));
                expected_peak = expected_peak.max(live.len());
                assert_eq!(pool.get(h).map(|t| t.id), Some(id));
            }
        } else if roll < 70 {
            // Despawn live
            if !live.is_empty() {
                let idx = rng.next_usize(live.len());
                let (h, expected_id) = live.remove(idx);
                let drops_before = drops.get();
                let removed = pool.despawn(h).expect("live handle must despawn");
                assert_eq!(removed.id, expected_id);
                assert_eq!(drops.get(), drops_before, "value returned before drop");
                drop(removed);
                assert_eq!(drops.get(), drops_before + 1, "value dropped once");
                assert!(pool.get(h).is_none());
                assert!(pool.despawn(h).is_none());
                push_stale(&mut stale, &mut stale_cursor, h);
            }
        } else if roll < 88 {
            // Get / get_mut live or stale
            if !live.is_empty() && (rng.next_u64() & 1 == 0) {
                let idx = rng.next_usize(live.len());
                let (h, expected_id) = live[idx];
                assert_eq!(pool.get(h).map(|t| t.id), Some(expected_id));
                let v = pool.get_mut(h).expect("live handle must resolve mutably");
                v.id = v.id.wrapping_add(1_000_000_000);
                live[idx].1 = v.id;
            } else if !stale.is_empty() {
                let idx = rng.next_usize(stale.len());
                let sh = stale[idx];
                assert!(pool.get(sh).is_none(), "stale handle must never resolve");
                assert!(pool.get_mut(sh).is_none(), "stale handle must never resolve mutably");
                assert!(!pool.contains(sh));
                assert!(pool.despawn(sh).is_none());
            }
        } else if roll < 99 {
            // Retain
            let mod_mask = (rng.next_u64() % 4) + 2; // 2..=5
            let drops_before = drops.get();
            let mut visited = 0usize;
            pool.retain(|_, item| {
                visited += 1;
                item.id % mod_mask != 0
            });
            assert_eq!(visited, live.len(), "retain must visit every live item once");
            let mut removed_count = 0u64;
            live.retain(|&(h, id)| {
                let keep = id % mod_mask != 0;
                if !keep {
                    removed_count += 1;
                    push_stale(&mut stale, &mut stale_cursor, h);
                }
                keep
            });
            assert_eq!(drops.get(), drops_before + removed_count);
        } else {
            // Clear
            let drops_before = drops.get();
            let prev_len = live.len() as u64;
            pool.clear();
            for (h, _) in live.drain(..) {
                push_stale(&mut stale, &mut stale_cursor, h);
            }
            assert_eq!(drops.get(), drops_before + prev_len);
            assert!(pool.is_empty());
        }

        // Periodic full invariant check.
        if op_idx % 512 == 0 {
            let st = pool.stats();
            assert_eq!(st.capacity, capacity);
            assert_eq!(st.active, live.len());
            assert_eq!(pool.len(), live.len());
            assert_eq!(st.peak, expected_peak);
            assert_eq!(st.recycled, expected_recycled);
            assert_eq!(st.rejected, expected_rejected);
            assert_eq!(st.retired, 0);
            assert_eq!(drops.get() + live.len() as u64, created);
            for &(h, id) in &live {
                assert_eq!(pool.get(h).map(|t| t.id), Some(id));
            }
            for &sh in &stale {
                assert!(pool.get(sh).is_none());
            }
        }
    }

    // Final stats and drop-exactly-once verification.
    let st = pool.stats();
    assert_eq!(
        (st.capacity, st.active, st.peak, st.recycled, st.rejected, st.retired),
        (capacity, live.len(), expected_peak, expected_recycled, expected_rejected, 0)
    );
    drop(pool);
    assert_eq!(drops.get(), created, "every spawned value must drop exactly once");
}

#[test]
fn pool_stress_recycle_oldest_1m_ops() {
    for (i, &cap) in [0usize, 1, 7, 256].iter().enumerate() {
        run_pool_fuzz(WhenFull::RecycleOldest, cap, 250_000, 0xA11C_E001 + i as u64);
    }
}

#[test]
fn pool_stress_skip_1m_ops() {
    for (i, &cap) in [0usize, 1, 7, 256].iter().enumerate() {
        run_pool_fuzz(WhenFull::Skip, cap, 250_000, 0xB0B0_0001 + i as u64);
    }
}

#[test]
fn pool_stress_reject_1m_ops() {
    for (i, &cap) in [0usize, 1, 7, 256].iter().enumerate() {
        run_pool_fuzz(WhenFull::Reject, cap, 250_000, 0xCAFE_0001 + i as u64);
    }
}

#[test]
fn pool_capacity_u32_max_panics() {
    let res = std::panic::catch_unwind(|| {
        let _ = Pool::<u8>::new(u32::MAX as usize, WhenFull::Skip);
    });
    assert!(res.is_err(), "capacity == u32::MAX must panic");
}

// ============================================================================
// 2. EVENTS STRESS (random producers and subscribers, overflow, misuse)
// ============================================================================

#[test]
fn events_random_producers_and_subscribers_exact_once_in_order() {
    let mut rng = Rng::new(0xE7E0_1234);
    let mut q: EventQueue<u64> = EventQueue::new(64, WhenFull::Reject);
    let subs: Vec<Subscriber<u64>> = (0..5).map(|_| q.subscribe()).collect();
    let mut expected_next: Vec<u64> = vec![0; subs.len()];
    let mut next_ev: u64 = 0;

    for _round in 0..10_000 {
        // Random number of producers pushing while keeping queue within capacity.
        let free = q.capacity() - q.len();
        let to_push = rng.next_usize(6).min(free);
        for _ in 0..to_push {
            assert_eq!(q.push(next_ev), PushOutcome::Stored);
            next_ev += 1;
        }

        // Random subset of subscribers read via either `read` or `pop_for`.
        for (i, &sub) in subs.iter().enumerate() {
            if rng.next_u64() % 3 == 0 {
                continue;
            }
            let expected_pending = (next_ev - expected_next[i]) as usize;
            assert_eq!(q.pending_for(sub), expected_pending);
            assert_eq!(q.has_pending(sub), expected_pending > 0);

            if rng.next_u64() & 1 == 0 {
                for &ev in q.read(sub) {
                    assert_eq!(ev, expected_next[i], "subscriber {i} out of order or duplicate");
                    expected_next[i] += 1;
                }
            } else {
                let take = rng.next_usize(expected_pending + 1);
                for _ in 0..take {
                    let ev = q.pop_for(sub).expect("pending event must pop");
                    assert_eq!(ev, expected_next[i], "subscriber {i} pop_for mismatch");
                    expected_next[i] += 1;
                }
            }
        }
    }

    // Drain remaining for all subscribers.
    for (i, &sub) in subs.iter().enumerate() {
        for &ev in q.read(sub) {
            assert_eq!(ev, expected_next[i]);
            expected_next[i] += 1;
        }
        assert_eq!(expected_next[i], next_ev, "subscriber {i} missed events");
    }
    assert!(q.is_empty());
    assert_eq!(q.stats().dropped(), 0);
    assert_eq!(q.stats().pushed, next_ev);
}

#[test]
fn events_overflow_and_drop_counting() {
    for &policy in &[WhenFull::RecycleOldest, WhenFull::Skip, WhenFull::Reject] {
        for &cap in &[0usize, 1, 5] {
            let mut rng = Rng::new(0xE7E0_9999 ^ (cap as u64 + 1));
            let drops = Rc::new(Cell::new(0u64));
            let mut q: EventQueue<Tracked> = EventQueue::new(cap, policy);
            let s1 = q.subscribe();
            let s2 = q.subscribe();
            let mut created = 0u64;
            let mut last_s1 = 0u64;
            let mut last_s2 = 0u64;

            for i in 1..=2_000u64 {
                created += 1;
                let out = q.push(Tracked { id: i, drops: Rc::clone(&drops) });
                if cap == 0 {
                    match policy {
                        WhenFull::RecycleOldest | WhenFull::Skip => {
                            assert_eq!(out, PushOutcome::Skipped);
                        }
                        WhenFull::Reject => assert_eq!(out, PushOutcome::Rejected),
                    }
                }
                if rng.next_u64() % 4 == 0 {
                    for ev in q.read(s1) {
                        assert!(ev.id > last_s1, "s1 order violation");
                        last_s1 = ev.id;
                    }
                }
                if rng.next_u64() % 7 == 0 {
                    for ev in q.read(s2) {
                        assert!(ev.id > last_s2, "s2 order violation");
                        last_s2 = ev.id;
                    }
                }
            }
            let st = q.stats();
            assert_eq!(st.dropped(), st.recycled + st.skipped + st.rejected);
            drop(q);
            assert_eq!(drops.get(), created, "every event must drop exactly once");
        }
    }
}

#[test]
fn events_wrong_queue_subscriber_panics() {
    let mut q1: EventQueue<u32> = EventQueue::new(4, WhenFull::Reject);
    let mut q2: EventQueue<u32> = EventQueue::new(4, WhenFull::Reject);
    let s1 = q1.subscribe();
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = q2.read(s1);
    }));
    assert!(res.is_err(), "using subscriber on another queue must panic");
}

// ============================================================================
// 3. FIXED STEP STRESS (1 hour no drift + extreme durations)
// ============================================================================

#[test]
fn fixed_step_one_hour_random_frames_no_drift() {
    let mut rng = Rng::new(0x57EF_0001);
    let mut step = FixedStep::new();
    let one_hour_ns: u128 = 3_600 * 1_000_000_000;
    let mut total_real_ns: u128 = 0;
    let mut last_alpha = 0.0f32;

    while total_real_ns < one_hour_ns {
        // Mix of 0 ns, tiny frames, normal 30..240 Hz frames, and occasional 250 ms hitches.
        let frame_ns: u64 = match rng.next_u64() % 20 {
            0 => 0,
            1 => 1,
            2..=17 => (rng.next_u64() % 33_000_000) + 1_000_000, // 1..34 ms
            _ => (rng.next_u64() % 200_000_000) + 67_000_000,    // 67..267 ms (triggers drops)
        };
        let remaining = one_hour_ns - total_real_ns;
        let clamped_ns = (frame_ns as u128).min(remaining) as u64;
        total_real_ns += clamped_ns as u128;

        let plan = step.advance(Duration::from_nanos(clamped_ns));
        assert!(plan.steps <= MAX_STEPS_PER_FRAME);
        assert!(plan.alpha >= 0.0 && plan.alpha < 1.0, "alpha out of [0,1): {}", plan.alpha);
        last_alpha = plan.alpha;
    }

    assert_eq!(total_real_ns, one_hour_ns);
    assert!(step.dropped_steps() > 0, "hitches should have caused dropped steps");
    // Exact integer identity: (total_steps + dropped_steps) == 3600 * 60 = 216_000.
    let expected_total_steps = (total_real_ns * u128::from(STEP_HZ)) / 1_000_000_000;
    assert_eq!(
        u128::from(step.total_steps()) + u128::from(step.dropped_steps()),
        expected_total_steps,
        "simulated + dropped steps must equal exact real time with zero drift"
    );
    assert_eq!(last_alpha, 0.0, "exact 1 hour boundary must leave zero fractional remainder");
}

#[test]
fn fixed_step_extreme_duration_max_after_partial_frame() {
    // Probes u64 overflow in `self.acc += ns * STEP_HZ` when self.acc > 15 and Duration::MAX arrives.
    let mut step = FixedStep::new();
    let _ = step.advance(Duration::from_millis(1));
    let plan = step.advance(Duration::MAX);
    assert_eq!(plan.steps, MAX_STEPS_PER_FRAME);
    assert!(plan.alpha >= 0.0 && plan.alpha < 1.0);
}

// ============================================================================
// 4. SCHEDULER STRESS (7, 10, 13, 59 Hz over 36,000 steps + misuse)
// ============================================================================

#[derive(Default)]
struct RateWorld {
    runs: [u64; 4],
    dt_sum: [f64; 4],
}

macro_rules! rate_sys {
    ($ty:ident, $name:literal, $hz:expr, $idx:expr) => {
        struct $ty;
        impl System<RateWorld> for $ty {
            const SPEC: SystemSpec = SystemSpec {
                name: $name,
                budget_us: 100,
                rate: Rate::Hz($hz),
                capacity: 1,
                when_full: WhenFull::Reject,
            };
            fn run(&mut self, world: &mut RateWorld, ctx: StepContext) {
                world.runs[$idx] += 1;
                world.dt_sum[$idx] += f64::from(ctx.dt);
            }
        }
    };
}

rate_sys!(Sys7, "hz_7", 7, 0);
rate_sys!(Sys10, "hz_10", 10, 1);
rate_sys!(Sys13, "hz_13", 13, 2);
rate_sys!(Sys59, "hz_59", 59, 3);

#[test]
fn scheduler_rates_7_10_13_59_over_36000_steps() {
    let mut world = RateWorld::default();
    let mut sched = Scheduler::new();
    sched.add_system(Sys7).unwrap();
    sched.add_system(Sys10).unwrap();
    sched.add_system(Sys13).unwrap();
    sched.add_system(Sys59).unwrap();

    const STEPS: u64 = 36_000; // 600 seconds
    for _ in 0..STEPS {
        sched.step(&mut world);
    }

    let expected = [7 * 600, 10 * 600, 13 * 600, 59 * 600];
    assert_eq!(world.runs, expected, "exact average rates over 36,000 steps");
    for (i, name) in ["hz_7", "hz_10", "hz_13", "hz_59"].iter().enumerate() {
        let t = sched.timing_by_name(name).unwrap();
        assert_eq!(t.run_count, expected[i]);
        // Sum of ctx.dt should be close to 600.0 s (within 0.2 s for final partial period).
        assert!((world.dt_sum[i] - 600.0).abs() < 0.2, "{name} dt_sum = {}", world.dt_sum[i]);
    }
}

#[test]
fn scheduler_misuse_and_budget_errors() {
    struct BadZeroHz;
    impl System<()> for BadZeroHz {
        const SPEC: SystemSpec =
            SystemSpec { name: "bad_0", budget_us: 10, rate: Rate::Hz(0), capacity: 1, when_full: WhenFull::Reject };
        fn run(&mut self, _: &mut (), _: StepContext) {}
    }

    struct Bad61Hz;
    impl System<()> for Bad61Hz {
        const SPEC: SystemSpec =
            SystemSpec { name: "bad_61", budget_us: 10, rate: Rate::Hz(61), capacity: 1, when_full: WhenFull::Reject };
        fn run(&mut self, _: &mut (), _: StepContext) {}
    }

    struct BadEventOnPeriodic;
    impl System<()> for BadEventOnPeriodic {
        const SPEC: SystemSpec =
            SystemSpec { name: "bad_ev", budget_us: 10, rate: Rate::Event, capacity: 1, when_full: WhenFull::Reject };
        fn run(&mut self, _: &mut (), _: StepContext) {}
    }

    struct BadZeroBudget;
    impl System<()> for BadZeroBudget {
        const SPEC: SystemSpec = SystemSpec {
            name: "bad_budget",
            budget_us: 0,
            rate: Rate::EveryStep,
            capacity: 1,
            when_full: WhenFull::Reject,
        };
        fn run(&mut self, _: &mut (), _: StepContext) {}
    }

    struct BadEmptyName;
    impl System<()> for BadEmptyName {
        const SPEC: SystemSpec =
            SystemSpec { name: "   ", budget_us: 10, rate: Rate::EveryStep, capacity: 1, when_full: WhenFull::Reject };
        fn run(&mut self, _: &mut (), _: StepContext) {}
    }

    struct Good;
    impl System<()> for Good {
        const SPEC: SystemSpec =
            SystemSpec { name: "good", budget_us: 50, rate: Rate::EveryStep, capacity: 1, when_full: WhenFull::Reject };
        fn run(&mut self, _: &mut (), _: StepContext) {}
    }

    struct ZeroCapEvSys;
    impl EventSystem<EventQueue<u32>, u32> for ZeroCapEvSys {
        const SPEC: SystemSpec =
            SystemSpec { name: "zero_cap", budget_us: 10, rate: Rate::Event, capacity: 1, when_full: WhenFull::Reject };
        fn queue(w: &EventQueue<u32>) -> &EventQueue<u32> {
            w
        }
        fn queue_mut(w: &mut EventQueue<u32>) -> &mut EventQueue<u32> {
            w
        }
        fn run(&mut self, _: &mut EventQueue<u32>, _: Subscriber<u32>, _: StepContext) {}
    }

    let mut sched = Scheduler::<()>::new();
    assert_eq!(sched.add_system(BadZeroHz).unwrap_err().info.code, "E0300");
    assert_eq!(sched.add_system(Bad61Hz).unwrap_err().info.code, "E0300");
    assert_eq!(sched.add_system(BadEventOnPeriodic).unwrap_err().info.code, "E0300");
    assert_eq!(sched.add_system(BadZeroBudget).unwrap_err().info.code, "E0301");
    assert_eq!(sched.add_system(BadEmptyName).unwrap_err().info.code, "E0301");
    sched.add_system(Good).unwrap();
    assert_eq!(sched.add_system(Good).unwrap_err().info.code, "E0302");

    assert_eq!(sched.load_budgets_str("not ron", "b.ron").unwrap_err().info.code, "E0304");
    assert_eq!(sched.load_budgets_str(r#"{ "good": 10, "good": 20 }"#, "b.ron").unwrap_err().info.code, "E0304");
    assert_eq!(sched.load_budgets_str(r#"{ "missing": 10 }"#, "b.ron").unwrap_err().info.code, "E0305");
    assert_eq!(sched.load_budgets_str(r#"{ "good": 0 }"#, "b.ron").unwrap_err().info.code, "E0306");
    assert_eq!(sched.load_budgets_str(r#"{ "good": -5 }"#, "b.ron").unwrap_err().info.code, "E0306");
    assert_eq!(sched.load_budgets_str(r#"{ "good": 5000000000 }"#, "b.ron").unwrap_err().info.code, "E0306");

    let mut q_zero: EventQueue<u32> = EventQueue::new(0, WhenFull::Reject);
    let mut ev_sched = Scheduler::<EventQueue<u32>>::new();
    assert_eq!(ev_sched.add_event_system(&mut q_zero, ZeroCapEvSys).unwrap_err().info.code, "E0301");
}

// ============================================================================
// 5. INPUT RECORDING STRESS (random round-trip, limits, extreme values)
// ============================================================================

#[test]
fn input_recording_random_events_roundtrip_exact() {
    let ron = r#"(
        actions: {
            "jump": [Key(Space), Pad(South)],
            "fire": [Mouse(Left), Pad(RightTrigger2)],
            "alt": [Mouse(Right), Key(KeyE)],
            "crouch": [Key(ControlLeft), Pad(East)],
        },
        axes: {
            "move_x": [Keys(neg: KeyA, pos: KeyD), Pad(axis: LeftStickX, deadzone: 0.15)],
            "move_y": [Keys(neg: KeyS, pos: KeyW), Pad(axis: LeftStickY, deadzone: 0.2)],
            "look_x": [MouseX(scale: 0.375)],
            "look_y": [MouseY(scale: -1.125)],
        },
    )"#;
    let map = ActionMap::from_ron_str(ron, "stress.ron").unwrap();
    let mut sampler = InputSampler::new(map.clone());
    let mut recorder = Recorder::new(5_000);
    let mut rng = Rng::new(0x1490_7777);

    let keys = [Key::Space, Key::KeyE, Key::ControlLeft, Key::KeyA, Key::KeyD, Key::KeyS, Key::KeyW];
    let mbtns = [MouseButton::Left, MouseButton::Right];
    let pbtns = [PadButton::South, PadButton::RightTrigger2, PadButton::East];
    let paxes = [PadAxis::LeftStickX, PadAxis::LeftStickY];

    for _ in 0..5_000 {
        let n_events = rng.next_usize(6);
        for _ in 0..n_events {
            let down = (rng.next_u64() & 1) == 1;
            let ev = match rng.next_usize(7) {
                0 => RawEvent::Key { key: keys[rng.next_usize(keys.len())], down },
                1 => RawEvent::Mouse { button: mbtns[rng.next_usize(mbtns.len())], down },
                2 => RawEvent::Pad { button: pbtns[rng.next_usize(pbtns.len())], down },
                3 => RawEvent::MouseMotion { dx: rng.next_f32_signed() * 500.0, dy: rng.next_f32_signed() * 500.0 },
                4 => RawEvent::PadAxis { axis: paxes[rng.next_usize(paxes.len())], value: rng.next_f32_signed() * 1.5 },
                5 => RawEvent::MouseMotion { dx: f32::NAN, dy: f32::INFINITY },
                _ => RawEvent::PadAxis { axis: PadAxis::LeftStickX, value: f32::NEG_INFINITY },
            };
            sampler.apply(ev);
        }
        let s = sampler.sample();
        assert!(recorder.record(s));
    }

    assert_eq!(recorder.len(), 5_000);
    assert_eq!(recorder.lost(), 0);

    let text = recorder.to_text(&map);
    let mut replayer = Replayer::from_text(&text, &map, "mem.json").unwrap();
    assert_eq!(replayer.remaining(), 5_000);

    let mut out = Vec::with_capacity(5_000);
    while let Some(s) = replayer.next_step() {
        out.push(s);
    }
    assert_eq!(replayer.remaining(), 0);
    assert_eq!(out, recorder.steps(), "replayed steps must equal recorded steps");
    // Check bit-level equality on finite axes too (excluding -0.0 vs +0.0 if any).
    for (i, (a, b)) in out.iter().zip(recorder.steps().iter()).enumerate() {
        assert_eq!((a.held, a.pressed, a.released), (b.held, b.pressed, b.released));
        for axis in 0..MAX_AXES {
            assert_eq!(
                a.axes[axis], b.axes[axis],
                "step {i} axis {axis} mismatch: {} vs {}",
                a.axes[axis], b.axes[axis]
            );
        }
    }

    // Rewind and replay a second time.
    replayer.rewind();
    let out2: Vec<StepInput> = std::iter::from_fn(|| replayer.next_step()).collect();
    assert_eq!(out, out2);
}

#[test]
fn input_recorder_capacity_zero_and_truncation() {
    let map = ActionMap::from_ron_str("(actions: { \"a\": [Key(Space)] })", "m.ron").unwrap();
    let mut rec0 = Recorder::new(0);
    assert!(!rec0.record(StepInput::default()));
    assert_eq!(rec0.len(), 0);
    assert_eq!(rec0.lost(), 1);
    let text0 = rec0.to_text(&map);
    assert!(text0.contains("\"truncated\":true"));
    let mut rep0 = Replayer::from_text(&text0, &map, "zero").unwrap();
    assert!(rep0.next_step().is_none());
}

#[test]
fn input_mouse_motion_overflow_breaks_recording_roundtrip() {
    // Probes finite MouseMotion accumulation overflowing to f32::INFINITY, which serializes
    // as JSON `null` and causes Replayer::from_text to fail with E0208.
    let map = ActionMap::from_ron_str(r#"(axes: { "look_x": [MouseX(scale: 1.0)] })"#, "m.ron").unwrap();
    let mut sampler = InputSampler::new(map.clone());
    sampler.apply(RawEvent::MouseMotion { dx: f32::MAX, dy: 0.0 });
    sampler.apply(RawEvent::MouseMotion { dx: f32::MAX, dy: 0.0 });
    let step = sampler.sample();
    assert!(step.axes[0].is_finite(), "accumulated mouse axis overflowed to non-finite: {}", step.axes[0]);
    let mut rec = Recorder::new(1);
    rec.record(step);
    let text = rec.to_text(&map);
    let mut rep = Replayer::from_text(&text, &map, "overflow.json").expect("must round-trip");
    assert_eq!(rep.next_step(), Some(step));
}

#[test]
fn input_replayer_rejects_non_string_action_names_in_header() {
    // Probes header["actions"] containing non-string elements being silently filtered out.
    let map = ActionMap::from_ron_str("(actions: { \"jump\": [Key(Space)] })", "m.ron").unwrap();
    let malformed = r#"{"format":"angine-input","version":1,"actions":["jump",123,null],"axes":[],"steps":0,"lost_steps":0,"truncated":false}"#;
    let err = Replayer::from_text(malformed, &map, "bad_hdr.json");
    assert!(err.is_err(), "header with non-string action entries must be rejected with E0208");
}

#[test]
fn input_action_map_max_limits_and_boundaries() {
    let mut cfg = InputConfig::default();
    let all_keys = [
        Key::KeyA,
        Key::KeyB,
        Key::KeyC,
        Key::KeyD,
        Key::KeyE,
        Key::KeyF,
        Key::KeyG,
        Key::KeyH,
        Key::KeyI,
        Key::KeyJ,
        Key::KeyK,
        Key::KeyL,
        Key::KeyM,
        Key::KeyN,
        Key::KeyO,
        Key::KeyP,
        Key::KeyQ,
        Key::KeyR,
        Key::KeyS,
        Key::KeyT,
        Key::KeyU,
        Key::KeyV,
        Key::KeyW,
        Key::KeyX,
        Key::KeyY,
        Key::KeyZ,
        Key::Digit0,
        Key::Digit1,
        Key::Digit2,
        Key::Digit3,
        Key::Digit4,
        Key::Digit5,
        Key::Digit6,
        Key::Digit7,
        Key::Digit8,
        Key::Digit9,
        Key::ArrowUp,
        Key::ArrowDown,
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::Space,
        Key::Enter,
        Key::Escape,
        Key::Tab,
        Key::Backspace,
        Key::ShiftLeft,
        Key::ShiftRight,
        Key::ControlLeft,
        Key::ControlRight,
        Key::AltLeft,
        Key::AltRight,
        Key::F1,
        Key::F2,
        Key::F3,
        Key::F4,
        Key::F5,
        Key::F6,
        Key::F7,
        Key::F8,
        Key::F9,
        Key::F10,
        Key::F11,
        Key::F12,
    ];
    for (i, &k) in all_keys.iter().enumerate() {
        cfg.actions.insert(format!("a{i:02}"), vec![Button::Key(k)]);
    }
    // 63 keys + 1 mouse button = 64 actions (exact MAX_ACTIONS).
    cfg.actions.insert("a63".into(), vec![Button::Mouse(MouseButton::Left)]);
    assert_eq!(cfg.actions.len(), MAX_ACTIONS);
    for i in 0..MAX_AXES {
        cfg.axes.insert(format!("x{i}"), vec![AxisBinding::MouseX { scale: 1.0 }]);
    }
    let map = ActionMap::from_config(&cfg, "max.ron").expect("64 actions and 8 axes must succeed");
    assert_eq!(map.action_names().len(), MAX_ACTIONS);
    assert_eq!(map.axis_names().len(), MAX_AXES);

    // 65th action fails with E0206.
    let mut cfg65 = cfg.clone();
    cfg65.actions.insert("a64".into(), vec![Button::Mouse(MouseButton::Right)]);
    assert_eq!(ActionMap::from_config(&cfg65, "65.ron").unwrap_err().info.code, "E0206");

    // 9th axis fails with E0206.
    let mut cfg9 = cfg;
    cfg9.axes.insert("x8".into(), vec![AxisBinding::MouseY { scale: 1.0 }]);
    assert_eq!(ActionMap::from_config(&cfg9, "9.ron").unwrap_err().info.code, "E0206");
}

// ============================================================================
// 6. ARENA EDGE CASES
// ============================================================================

#[test]
fn arena_extreme_alignment_and_zero_capacity() {
    #[repr(align(64))]
    #[derive(Clone, Copy)]
    struct Aligned64(#[allow(dead_code)] [u8; 64]);

    let mut frame = FrameArena::new(128);
    let _ = frame.alloc(1u8).unwrap();
    let a = frame.alloc(Aligned64([7; 64])).unwrap();
    assert_eq!(a as *mut Aligned64 as usize % 64, 0);
    assert!(frame.alloc(Aligned64([8; 64])).is_err());
    frame.reset();
    assert_eq!(frame.used(), 0);
    assert!(frame.high_water() >= 64);

    let zone = ZoneArena::new(0);
    assert!(zone.alloc(1u8).is_err());
    assert!(zone.alloc(()).is_ok());
}
