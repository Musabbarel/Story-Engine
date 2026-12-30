//! The player on foot without a window: walk a second on a floor, read the eye and the footsteps.
//! Run: cargo run -p story-engine --example fps

use glam::Vec3;
use story_engine::core::event::EventQueue;
use story_engine::core::input::{ActionMap, InputSampler, Key, RawEvent};
use story_engine::core::pool::WhenFull;
use story_engine::fps::{Booms, Cues, Pad, Walker, camera};
use story_engine::physics::{Bodies, BodiesConfig, Collider, Pose, Shape, StaticWorld};

const BINDINGS: &str = r#"(
    actions: { "run": [Key(ShiftLeft)], "jump": [Key(Space)], "crouch": [Key(ControlLeft)] },
    axes: { "move_x": [Keys(neg: KeyA, pos: KeyD)], "move_y": [Keys(neg: KeyS, pos: KeyW)] },
)"#;

fn main() -> Result<(), story_engine::core::error::EngineError> {
    let floor = Collider::new(0, Shape::cuboid(Vec3::new(20.0, 0.5, 20.0))?, Pose::at(Vec3::new(0.0, -0.5, 0.0)));
    let statics = StaticWorld::build(&[], &[floor]);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut walker = Walker::new(Vec3::new(0.0, 0.01, 0.0), 3.3, 5.5, &mut bodies)?;
    let map = ActionMap::from_ron_str(BINDINGS, "input.ron")?;
    let mut sampler = InputSampler::new(map.clone());
    let (booms, mut cues) = (Booms::new(16), Cues::default());

    let mut impacts = EventQueue::new(16, WhenFull::RecycleOldest);
    sampler.apply(RawEvent::Key { key: Key::KeyW, down: true });
    for _ in 0..60 {
        let pad = Pad { map: &map, input: sampler.sample() };
        walker.look(pad);
        bodies.step(&statics, &mut impacts);
        if walker.walk(pad, &statics, &mut bodies) {
            cues.push(0, walker.player.position);
        }
    }
    let eye = camera::eye(&walker, 1.0, Some((&booms, 60)));
    println!("feet {:.2} eye {:.2} footsteps {}", walker.player.position, eye, cues.len());
    Ok(())
}
