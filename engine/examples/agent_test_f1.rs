//! Headless F1 clean-agent test written solely from AGENTS.md and docs/ai/*.md.
//! Run: cargo run -p angine-engine --example agent_test_f1

use angine_engine::core::event::{EventQueue, Subscriber};
use angine_engine::core::input::{
    ActionId, ActionMap, AxisId, InputSampler, Key, RawEvent, Recorder, Replayer, StepInput,
};
use angine_engine::core::measure::{self, CountingAlloc};
use angine_engine::core::pool::{Pool, WhenFull};
use angine_engine::core::system::{EventSystem, Rate, Scheduler, StepContext, System, SystemSpec};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const BINDINGS_RON: &str = r#"(
    actions: {
        "sprint": [Key(ShiftLeft)],
        "fire": [Key(Space)],
    },
    axes: {
        "move_x": [Keys(neg: KeyA, pos: KeyD)],
        "move_y": [Keys(neg: KeyS, pos: KeyW)],
    },
)"#;

const BULLET_CAPACITY: usize = 256;
const BULLET_LIFETIME_SECS: f32 = 2.0;
const BULLET_SPEED: f32 = 12.0;
const TARGET_RADIUS_M: f32 = 15.0;
const TARGET_RADIUS_SQ: f32 = TARGET_RADIUS_M * TARGET_RADIUS_M;
const HIT_RADIUS_SQ: f32 = 1.0;
const SIM_STEPS: usize = 600;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bullet {
    pos: [f32; 2],
    vel: [f32; 2],
    ttl: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    pos: [f32; 2],
    hp: i32,
    hits_taken: u32,
    scans_in_range: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    target_idx: usize,
    damage: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct FinalState {
    player_pos: [f32; 2],
    active_bullets: usize,
    total_fired: u64,
    total_hits: u64,
    targets: [Target; 6],
}

struct World {
    player_pos: [f32; 2],
    input: StepInput,
    sprint_id: ActionId,
    fire_id: ActionId,
    move_x_id: AxisId,
    move_y_id: AxisId,
    bullets: Pool<Bullet>,
    targets: [Target; 6],
    hits: EventQueue<Hit>,
    total_fired: u64,
    total_hits: u64,
}

impl World {
    fn new(map: &ActionMap, initial_input: StepInput) -> Self {
        Self {
            player_pos: [0.0, 0.0],
            input: initial_input,
            sprint_id: map.action("sprint").expect("sprint action"),
            fire_id: map.action("fire").expect("fire action"),
            move_x_id: map.axis("move_x").expect("move_x axis"),
            move_y_id: map.axis("move_y").expect("move_y axis"),
            bullets: Pool::new(BULLET_CAPACITY, WhenFull::RecycleOldest),
            targets: [
                Target { pos: [6.0, 0.0], hp: 1000, hits_taken: 0, scans_in_range: 0 },
                Target { pos: [10.0, 4.0], hp: 1000, hits_taken: 0, scans_in_range: 0 },
                Target { pos: [14.0, 0.0], hp: 1000, hits_taken: 0, scans_in_range: 0 },
                Target { pos: [25.0, 0.0], hp: 1000, hits_taken: 0, scans_in_range: 0 },
                Target { pos: [-30.0, 20.0], hp: 1000, hits_taken: 0, scans_in_range: 0 },
                Target { pos: [0.0, 50.0], hp: 1000, hits_taken: 0, scans_in_range: 0 },
            ],
            hits: EventQueue::from_spec(&HitReactionSystem::SPEC),
            total_fired: 0,
            total_hits: 0,
        }
    }

    fn snapshot(&self) -> FinalState {
        FinalState {
            player_pos: self.player_pos,
            active_bullets: self.bullets.len(),
            total_fired: self.total_fired,
            total_hits: self.total_hits,
            targets: self.targets,
        }
    }
}

struct PlayerMoveSystem;
impl System<World> for PlayerMoveSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "player_move",
        budget_us: 50,
        rate: Rate::EveryStep,
        capacity: 1,
        when_full: WhenFull::Reject,
    };

    fn run(&mut self, world: &mut World, ctx: StepContext) {
        let speed = if world.input.held(world.sprint_id) { 8.0 } else { 4.0 };
        let mx = world.input.axis(world.move_x_id);
        let my = world.input.axis(world.move_y_id);
        world.player_pos[0] += mx * speed * ctx.dt;
        world.player_pos[1] += my * speed * ctx.dt;
    }
}

struct BulletFireSystem;
impl System<World> for BulletFireSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "bullet_fire",
        budget_us: 50,
        rate: Rate::Hz(20),
        capacity: BULLET_CAPACITY,
        when_full: WhenFull::RecycleOldest,
    };

    fn run(&mut self, world: &mut World, _ctx: StepContext) {
        let dir_y = if world.input.held(world.fire_id) { 0.25 } else { 0.0 };
        let _ = world.bullets.spawn(Bullet {
            pos: world.player_pos,
            vel: [BULLET_SPEED, dir_y * BULLET_SPEED],
            ttl: BULLET_LIFETIME_SECS,
        });
        world.total_fired += 1;
    }
}

struct BulletUpdateSystem;
impl System<World> for BulletUpdateSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "bullet_update",
        budget_us: 150,
        rate: Rate::EveryStep,
        capacity: BULLET_CAPACITY,
        when_full: WhenFull::RecycleOldest,
    };

    fn run(&mut self, world: &mut World, ctx: StepContext) {
        let targets = &world.targets;
        let hits = &mut world.hits;
        world.bullets.retain(|_, b| {
            b.pos[0] += b.vel[0] * ctx.dt;
            b.pos[1] += b.vel[1] * ctx.dt;
            b.ttl -= ctx.dt;
            if b.ttl <= 0.0 {
                return false;
            }
            for (idx, t) in targets.iter().enumerate() {
                let dx = b.pos[0] - t.pos[0];
                let dy = b.pos[1] - t.pos[1];
                if dx * dx + dy * dy <= HIT_RADIUS_SQ {
                    let _ = hits.push(Hit { target_idx: idx, damage: 10 });
                    return false;
                }
            }
            true
        });
    }
}

struct HitReactionSystem;
impl EventSystem<World, Hit> for HitReactionSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "hit_reaction",
        budget_us: 50,
        rate: Rate::Event,
        capacity: 64,
        when_full: WhenFull::Reject,
    };

    fn queue(world: &World) -> &EventQueue<Hit> {
        &world.hits
    }

    fn queue_mut(world: &mut World) -> &mut EventQueue<Hit> {
        &mut world.hits
    }

    fn run(&mut self, world: &mut World, sub: Subscriber<Hit>, _ctx: StepContext) {
        for ev in world.hits.read(sub) {
            let t = &mut world.targets[ev.target_idx];
            t.hp -= ev.damage;
            t.hits_taken += 1;
            world.total_hits += 1;
        }
    }
}

struct TargetScanSystem;
impl System<World> for TargetScanSystem {
    const SPEC: SystemSpec =
        SystemSpec { name: "target_scan", budget_us: 60, rate: Rate::Hz(10), capacity: 6, when_full: WhenFull::Reject };

    fn run(&mut self, world: &mut World, _ctx: StepContext) {
        let [px, py] = world.player_pos;
        for t in &mut world.targets {
            let dx = t.pos[0] - px;
            let dy = t.pos[1] - py;
            if dx * dx + dy * dy <= TARGET_RADIUS_SQ {
                t.scans_in_range += 1;
            }
        }
    }
}

fn record_600_steps(map: &ActionMap) -> String {
    let mut sampler = InputSampler::new(map.clone());
    let mut recorder = Recorder::new(SIM_STEPS);

    for step in 0..SIM_STEPS {
        match step {
            0 => sampler.apply(RawEvent::Key { key: Key::KeyD, down: true }),
            60 => sampler.apply(RawEvent::Key { key: Key::ShiftLeft, down: true }),
            120 => {
                sampler.apply(RawEvent::Key { key: Key::KeyW, down: true });
                sampler.apply(RawEvent::Key { key: Key::Space, down: true });
            }
            200 => {
                sampler.apply(RawEvent::Key { key: Key::KeyD, down: false });
                sampler.apply(RawEvent::Key { key: Key::ShiftLeft, down: false });
            }
            300 => {
                sampler.apply(RawEvent::Key { key: Key::KeyW, down: false });
                sampler.apply(RawEvent::Key { key: Key::KeyA, down: true });
                sampler.apply(RawEvent::Key { key: Key::Space, down: false });
            }
            420 => {
                sampler.apply(RawEvent::Key { key: Key::KeyA, down: false });
                sampler.apply(RawEvent::Key { key: Key::KeyS, down: true });
            }
            540 => sampler.apply(RawEvent::Key { key: Key::KeyS, down: false }),
            _ => {}
        }
        let step_input = sampler.sample();
        assert!(recorder.record(step_input), "recorder must not overflow");
    }
    assert_eq!(recorder.lost(), 0);
    recorder.to_text(map)
}

fn run_replay(map: &ActionMap, recording_text: &str) -> (FinalState, String, u64, u64) {
    let mut replayer = Replayer::from_text(recording_text, map, "recording.json").expect("valid recording");
    let mut sampler_init = InputSampler::new(map.clone());
    let initial_input = sampler_init.sample();
    let mut world = World::new(map, initial_input);

    let mut sched = Scheduler::new();
    sched.add_system(PlayerMoveSystem).expect("add player_move");
    sched.add_system(BulletFireSystem).expect("add bullet_fire");
    sched.add_system(BulletUpdateSystem).expect("add bullet_update");
    sched.add_event_system(&mut world, HitReactionSystem).expect("add hit_reaction");
    sched.add_system(TargetScanSystem).expect("add target_scan");

    let mut max_allocs_per_step: u64 = 0;
    let mut total_allocs: u64 = 0;
    let mut steps_run: usize = 0;

    while let Some(step_input) = replayer.next_step() {
        measure::section_begin();
        world.input = step_input;
        sched.step(&mut world);
        let step_allocs = measure::section_end();
        if step_allocs > max_allocs_per_step {
            max_allocs_per_step = step_allocs;
        }
        total_allocs += step_allocs;
        steps_run += 1;
    }

    assert_eq!(steps_run, SIM_STEPS);
    (world.snapshot(), sched.format_report(), max_allocs_per_step, total_allocs)
}

fn main() {
    let map = ActionMap::from_ron_str(BINDINGS_RON, "bindings.ron").expect("valid bindings");
    let recording_text = record_600_steps(&map);

    let (state1, report1, max_allocs1, total_allocs1) = run_replay(&map, &recording_text);
    let (state2, _report2, max_allocs2, total_allocs2) = run_replay(&map, &recording_text);

    assert_eq!(state1, state2, "replay 1 and replay 2 must yield identical final state");
    assert_eq!(max_allocs1, 0, "replay 1 must have zero allocations per step");
    assert_eq!(max_allocs2, 0, "replay 2 must have zero allocations per step");

    print!("{report1}");
    println!("final state: {state1:?}");
    println!(
        "allocs per step max: replay1={max_allocs1}, replay2={max_allocs2}; total={}/{}",
        total_allocs1, total_allocs2
    );
}
