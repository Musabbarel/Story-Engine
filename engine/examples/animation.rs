//! Run with cargo run --release -p angine-engine --example animation
use angine_engine::{
    anim::*,
    core::{event::EventQueue, measure, pool::WhenFull},
};
use glam::{Mat4, Quat, Vec3};
use std::{hint::black_box, time::Instant};

#[global_allocator]
static ALLOC: measure::CountingAlloc = measure::CountingAlloc;

fn motion(rig: &Skeleton, amplitude: f32) -> Clip<'_> {
    let mut tracks = vec![Tracks::default(); MAX_BONES];
    for (i, k) in tracks.iter_mut().enumerate() {
        for frame in 0..=60 {
            let t = frame as f32 / 60.0;
            let wave = (std::f32::consts::TAU * t + i as f32).sin() * amplitude;
            k.translation.push((t, if i == 0 { Vec3::X * wave } else { Vec3::Y * 0.1 }));
            k.rotation.push((t, Quat::from_rotation_x(wave)));
            k.scale.push((t, Vec3::ONE));
        }
    }
    Clip::new(rig, 1.0, &tracks).unwrap()
}
fn main() {
    let bones = (0..MAX_BONES)
        .map(|i| Bone {
            name: format!("bone_{i}"),
            parent: i.checked_sub(1).map(|p| p / 2),
            rest: Transform { translation: Vec3::Y * 0.1, ..Transform::IDENTITY },
            inverse_bind: Mat4::from_translation(-Vec3::Y * (i + 1).ilog2() as f32 * 0.1),
        })
        .collect();
    let rig = Skeleton::new(bones, vec![Socket { name: "hand_r".into(), bone: 36, offset: Mat4::IDENTITY }]).unwrap();
    let walk = motion(&rig, 0.2);
    let run = motion(&rig, 0.4);
    let carry = motion(&rig, 0.05);
    let character = Character::parse(
        "characters/guard.ron",
        r#"(actions:[
        (name:"walk",clip:"walk",loop:true),
        (name:"run",clip:"run",loop:true,fade:120.0,events:[(time:0.18,event:"foot")]),
        (name:"carry",clip:"carry",loop:true)
    ])"#,
        &[("walk", &walk), ("run", &run), ("carry", &carry)],
        &["foot"],
    )
    .unwrap();
    let mut players: Vec<_> = (0..12)
        .map(|id| {
            let mut p = Player::new(id, character.action("walk").unwrap());
            p.play(character.action("run").unwrap());
            p.layer(character.action("carry"), u64::MAX << 24, 0.8);
            (p, Palette::default())
        })
        .collect();
    let hand = rig.socket("hand_r").unwrap();
    let mut queue = EventQueue::new(64, WhenFull::Reject);
    let mut samples = Vec::with_capacity(6000);
    measure::section_begin();
    for step in 0..6120 {
        let start = Instant::now();
        for (p, out) in &mut players {
            p.step(Update::Full, &mut queue);
            p.render(0.5, out);
            black_box(out.rows());
            black_box(out.socket_world(Mat4::IDENTITY, hand));
        }
        for e in queue.drain() {
            black_box(e);
        }
        if step >= 120 {
            samples.push(start.elapsed().as_secs_f64() * 1000.0)
        }
    }
    let allocations = measure::section_end();
    assert_eq!(allocations, 0);
    assert_eq!(queue.stats().dropped(), 0);
    println!(
        "12 x 48, 6000 steps, mean {:.6} ms, p99 {:.6} ms, {allocations} allocations, walk {:?}",
        measure::mean(&samples),
        measure::percentile(&samples, 99.0),
        walk.compression()
    );
}
