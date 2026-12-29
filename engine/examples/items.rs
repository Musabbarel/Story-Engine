//! A pistol and a sword from `examples/items/*.ron` against a crate. Run: cargo run -p angine-engine --example items
use angine_engine::combat::{
    ActionDef, Ballistics, Casing, ClipInfo, Damage, Death, Health, ItemSet, Marker, Markers, Melee, NOBODY, Names,
    Weapon, WeaponInput,
};
use angine_engine::core::event::EventQueue;
use angine_engine::core::pool::WhenFull;
use angine_engine::physics::{Collider, ObjectId, Pose, Scene, Shape, StaticWorld};
use glam::{Mat4, Quat, Vec3};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Loading: the only part that allocates. The game lists what its item files may name.
    let clip = |name, seconds, markers: &[Marker]| ClipInfo { name, seconds, markers: Markers::of(markers) };
    let clips = [
        clip("pistol_draw", 0.3, &[]),
        clip("pistol_idle", 1.0, &[]),
        clip("pistol_fire", 0.25, &[]),
        clip("pistol_reload", 1.2, &[Marker::ReloadDone]),
        clip("pistol_holster", 0.3, &[]),
        clip("rifle_draw", 0.5, &[]),
        clip("rifle_idle", 1.0, &[]),
        clip("rifle_fire", 0.1, &[]),
        clip("rifle_reload", 2.0, &[]),
        clip("rifle_holster", 0.5, &[]),
        clip("sword_draw", 0.4, &[]),
        clip("sword_idle", 1.0, &[]),
        clip("sword_swing", 0.6, &[]),
        clip("sword_holster", 0.4, &[]),
    ];
    let names = Names {
        models: &["pistol", "rifle", "sword"],
        sockets: &["hand_r"],
        sounds: &["shot", "magazine", "click", "swish"],
        clips: &clips,
        kinds: &["bullet", "blade"],
        events: &[],
    };
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/items");
    let items = ItemSet::load_dir(dir, &names).map_err(|e| format!("{e:?}"))?;
    let (pistol, sword) = (items.get("pistol").expect("pistol.ron"), items.get("sword").expect("sword.ron"));
    let ActionDef::Melee(blade) = sword.action else { return Err("sword.ron is not Melee".into()) };

    let world = StaticWorld::default();
    let crates = [Collider::new(1, Shape::cuboid(Vec3::splat(0.3))?, Pose::at(Vec3::new(0.0, 0.0, -1.0)))];
    let scene = Scene { world: &world, moving: &crates };
    let mut health = Health::new(100.0, 0.0);
    let mut damage = EventQueue::<Damage>::new(256, WhenFull::Reject);
    let mut deaths = EventQueue::<Death>::new(16, WhenFull::Reject);
    let mut ballistics = Ballistics::new(1);
    let mut melee = Melee::new(blade)?;
    let (mut gun, mut steel) = (Weapon::new(pistol, 2), Weapon::new(sword, 3));

    // One call each per 60 Hz step. Press fire once a second, swing once a second.
    for step in 0..240u32 {
        let input = WeaponInput { draw: step == 0, use_pressed: step % 60 == 30, ..Default::default() };
        // With real animation, set `markers` from the `AnimEvent`s of the item's clips.
        let shot = gun.step(pistol, input);
        if shot.fire {
            ballistics.fire(scene, pistol, Vec3::ZERO, Vec3::NEG_Z, NOBODY, &mut damage);
        }
        if shot.eject {
            ballistics.eject(Casing { position: Vec3::ZERO, velocity: Vec3::X, item: 0 });
        }
        ballistics.step(scene, &mut damage);

        let swing = steel.step(sword, input);
        // The hand socket matrix, normally from `Palette::socket_world`.
        let turn = (((step % 60) as f32 - 46.0) * 0.1).clamp(-1.5, 1.5);
        let hand = Mat4::from_rotation_translation(Quat::from_rotation_y(turn), Vec3::ZERO);
        melee.step(scene, melee.blade(hand), swing.swing_started, swing.swinging, NOBODY, &mut damage);

        health.tick();
        for hit in damage.drain() {
            if hit.target == ObjectId::Moving(1) {
                let outcome = health.apply(&hit, &mut deaths);
                println!(
                    "step {step}: {} damage -> {outcome:?}, {} left",
                    names.kinds[usize::from(hit.kind)],
                    health.current()
                );
            }
        }
    }
    assert_eq!(deaths.drain().count(), 1);
    println!("recoil pitch {:.4} rad, {} casings", gun.recoil().pitch, ballistics.casings.len());
    Ok(())
}
