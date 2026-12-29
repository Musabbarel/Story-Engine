//! Complete example referenced by `docs/ai/systems.md`.
//! Run: `cargo run -p angine-engine --example systems`

use angine_engine::core::event::{EventQueue, Subscriber};
use angine_engine::core::measure::{self, CountingAlloc};
use angine_engine::core::pool::{Pool, WhenFull};
use angine_engine::core::system::{EventSystem, Rate, Scheduler, StepContext, System, SystemSpec};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[derive(Clone, Copy)]
struct PassportStamped {
    gate_id: usize,
}

struct Guard {
    pos: [f32; 2],
    alert: f32,
}

struct MovingBarrier {
    gate_id: usize,
    open_fraction: f32,
}

struct CheckpointWorld {
    player_pos: [f32; 2],
    guards: [Guard; 4],
    gate_open: [f32; 2],
    active_barriers: Pool<MovingBarrier>,
    stamped: EventQueue<PassportStamped>,
}

/// 1. Event-driven: runs ONLY on steps where a passport was stamped.
struct GateUnlockSystem;

impl EventSystem<CheckpointWorld, PassportStamped> for GateUnlockSystem {
    const SPEC: SystemSpec =
        SystemSpec { name: "gate_unlock", budget_us: 30, rate: Rate::Event, capacity: 8, when_full: WhenFull::Reject };

    fn queue(world: &CheckpointWorld) -> &EventQueue<PassportStamped> {
        &world.stamped
    }

    fn queue_mut(world: &mut CheckpointWorld) -> &mut EventQueue<PassportStamped> {
        &mut world.stamped
    }

    fn run(&mut self, world: &mut CheckpointWorld, sub: Subscriber<PassportStamped>, _ctx: StepContext) {
        for ev in world.stamped.read(sub) {
            let start = world.gate_open[ev.gate_id];
            let _ = world.active_barriers.spawn(MovingBarrier { gate_id: ev.gate_id, open_fraction: start });
        }
    }
}

/// 2. 10 Hz + nearby-only: distant guards outside 12 m (`dist_sq > 144.0`) are skipped immediately.
struct GuardLookSystem;

impl System<CheckpointWorld> for GuardLookSystem {
    const SPEC: SystemSpec =
        SystemSpec { name: "guard_look", budget_us: 80, rate: Rate::Hz(10), capacity: 4, when_full: WhenFull::Reject };

    fn run(&mut self, world: &mut CheckpointWorld, ctx: StepContext) {
        const NEAR_SQ: f32 = 12.0 * 12.0;
        let [px, py] = world.player_pos;
        for guard in &mut world.guards {
            let dx = guard.pos[0] - px;
            let dy = guard.pos[1] - py;
            if dx * dx + dy * dy > NEAR_SQ {
                continue;
            }
            guard.alert = (guard.alert + 0.5 * ctx.dt).min(1.0);
        }
    }
}

/// 3. EveryStep: touches ONLY currently moving barriers in the dense pool, then despawns them.
struct BarrierSlideSystem;

impl System<CheckpointWorld> for BarrierSlideSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "barrier_slide",
        budget_us: 40,
        rate: Rate::EveryStep,
        capacity: 4,
        when_full: WhenFull::RecycleOldest,
    };

    fn run(&mut self, world: &mut CheckpointWorld, ctx: StepContext) {
        let gate_open = &mut world.gate_open;
        world.active_barriers.retain(|_, b| {
            b.open_fraction = (b.open_fraction + 1.5 * ctx.dt).min(1.0);
            gate_open[b.gate_id] = b.open_fraction;
            b.open_fraction < 1.0
        });
    }
}

fn main() {
    let mut world = CheckpointWorld {
        player_pos: [0.0, 2.0],
        guards: [
            Guard { pos: [1.5, 3.0], alert: 0.0 },
            Guard { pos: [-2.0, 4.0], alert: 0.0 },
            Guard { pos: [45.0, 30.0], alert: 0.0 },
            Guard { pos: [-60.0, 15.0], alert: 0.0 },
        ],
        gate_open: [0.0; 2],
        active_barriers: Pool::new(BarrierSlideSystem::SPEC.capacity, BarrierSlideSystem::SPEC.when_full),
        stamped: EventQueue::from_spec(&GateUnlockSystem::SPEC),
    };

    let mut sched = Scheduler::new();
    sched.add_event_system(&mut world, GateUnlockSystem).expect("register gate_unlock");
    sched.add_system(GuardLookSystem).expect("register guard_look");
    sched.add_system(BarrierSlideSystem).expect("register barrier_slide");
    sched.load_budgets_str(r#"{ "guard_look": 100 }"#, "budgets.ron").expect("apply budgets.ron");

    measure::section_begin();
    for step in 0..600u32 {
        if step == 30 || step == 240 {
            world.stamped.push(PassportStamped { gate_id: (step == 240) as usize });
        }
        sched.step(&mut world);
    }
    let allocs = measure::section_end();
    assert_eq!(allocs, 0, "steady-state steps must never allocate");
    assert_eq!(world.gate_open, [1.0, 1.0]);

    print!("{}", sched.format_report());
    println!("allocs in 600 steps: {allocs}");
}
