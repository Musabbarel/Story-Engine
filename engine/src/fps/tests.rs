use glam::{Mat4, Quat, Vec3};

use super::hands::{next_owned, switch};
use super::{Booms, Cues, level, people};
use crate::anim::{Character, Clip, Palette, Tracks};
use crate::combat::{Blast, Damage, Flash, NOBODY, Shake};
use crate::core::event::EventQueue;
use crate::core::names::Names;
use crate::core::pool::WhenFull;
use crate::npc::{CharacterNames, NpcEvent, NpcSet, Npcs};
use crate::package::{BreakRec, ColliderRec, NONE, NodeRec, Package, VolumeRec};
use crate::physics::{Bodies, BodiesConfig, Layers};

#[test]
fn the_wheel_skips_what_is_not_owned_and_goes_round() {
    let owned = [true, false, true, false];
    assert_eq!(next_owned(&owned, None, 1), Some(0));
    assert_eq!(next_owned(&owned, Some(0), 1), Some(2));
    assert_eq!(next_owned(&owned, Some(2), 1), Some(0));
    assert_eq!(next_owned(&owned, None, -1), Some(2));
    assert_eq!(next_owned(&[false; 4], Some(1), 1), None);
    let mut current = None;
    switch(&mut current, None, &[]);
    assert_eq!(current, None);
}

#[test]
fn blasts_and_cues_keep_their_fixed_size() {
    let mut bodies = Bodies::new(BodiesConfig::default());
    let feet = Vec3::ZERO;
    let walker = super::Walker::new(feet, 3.0, 5.0, &mut bodies).unwrap();
    let flash = Flash { color: (1.0, 1.0, 1.0), intensity: 2.0, seconds: 0.5 };
    let shake = Shake { strength: 0.1, seconds: 1.0 };
    let source = Bodies::object(walker.player.body());
    let blast = Blast { position: feet, kind: 0, source, effect: 0, sound: 0, flash, shake };
    let mut booms = Booms::new(2);
    (0..3).for_each(|n| booms.add(&blast, n));
    assert_eq!((booms.len(), booms[0].step), (2, 1));
    assert_eq!(booms.flashes(10).count(), 2);
    assert!(booms.shake(feet, 10, 1.0).length() > 0.0);
    booms.expire(200);
    assert!(booms.is_empty());

    let mut cues = Cues::default();
    (0..100).for_each(|n| cues.push(n, feet));
    assert_eq!(cues.len(), 64);
}

#[test]
fn a_full_cast_and_the_hands_fit_one_frame() {
    let mut draws = crate::render::DrawList::with_capacity(1);
    for n in 0..=crate::npc::MAX_NPCS {
        draws.push_pose(&Palette::default()).unwrap_or_else(|e| panic!("pose {n}: {e}"));
    }
}

/// A level of one node per name, all without a parent.
fn nodes(names: &[&str]) -> Package {
    let mut p = Package::default();
    for (i, name) in names.iter().enumerate() {
        p.names.push((*name).into());
        let rest = NodeRec { parent: NONE, r: [0., 0., 0., 1.], s: [1.; 3], ..NodeRec::default() };
        p.nodes.push(NodeRec { name: i as u32, ..rest });
    }
    p
}

#[test]
fn every_bad_collider_and_breakable_is_reported_with_its_node() {
    let mut p = nodes(&["fine", "flat_box", "no_hull", "vase", "pane"]);
    let collider = |node, kind, size| ColliderRec { node, kind, size, ..ColliderRec::default() };
    p.colliders = vec![collider(0, 0, [1.; 3]), collider(1, 0, [1., 0., 1.]), collider(2, 3, [0.; 3])];
    let errors = format!("{:?}", level::statics(&p, Layers::DEFAULT).err().unwrap());
    assert!(errors.contains("flat_box") && errors.contains("no_hull") && !errors.contains("fine"), "{errors}");

    p.breakables = [3, 4].map(|node| BreakRec { node, event: NONE, ..BreakRec::default() }).to_vec();
    let errors = level::breakables(&p, &mut Bodies::new(BodiesConfig::default()), 4).err().unwrap();
    let errors = format!("{errors:?}");
    assert!(errors.contains("vase") && errors.contains("pane"), "{errors}");
}

#[test]
fn a_death_is_shown_and_the_npc_events_stay_for_the_game() {
    let actions = ["idle", "walk", "run", "talk", "turn"].map(|name| (name, 1.0));
    let names = Names { characters: &[CharacterNames { name: "guard", actions: &actions }], ..Names::NONE };
    let set = NpcSet::parse(
        r#"(points: [(name: "a", at: (0.0, 0.0, 0.0))], links: [])"#,
        &[("guard", r#"(character: "guard", start: "a", health: 10.0)"#)],
        &names,
        &[],
    )
    .unwrap();
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut npcs = Npcs::new(set, &mut bodies).unwrap();
    let skeleton = crate::render::models::person_skeleton().clone();
    let tracks = vec![Tracks::default(); skeleton.bones().len()];
    let clip = Clip::new(&skeleton, 1.0, &tracks).unwrap();
    let actions = r#"(actions: [(name: "idle", clip: "c", loop: true), (name: "death", clip: "c")])"#;
    let character = Character::parse("person.ron", actions, &[("c", &clip)], &[]).unwrap();
    let rig = level::Rig { package: Package::default(), skeleton, character, armature: Mat4::IDENTITY };
    let mut people = people::people(&npcs, std::slice::from_ref(&rig)).unwrap();

    let target = Bodies::object(npcs.body(0).unwrap());
    let hit =
        Damage { source: NOBODY, target, amount: 99.0, point: Vec3::ZERO, direction: Vec3::X, impulse: 0.0, kind: 0 };
    npcs.damage(&hit, &mut bodies);
    let mut markers = EventQueue::new(4, WhenFull::Skip);
    for _ in 0..3 {
        people::animate(&mut people, &npcs, std::slice::from_ref(&rig), &mut markers, None, None, &mut Cues::default());
    }
    assert!(people[0].dead);
    assert_eq!(npcs.events.drain().collect::<Vec<_>>(), [NpcEvent::Died { npc: 0 }]);
}

#[test]
fn a_spawn_keeps_the_direction_of_its_node() {
    let mut p = nodes(&["turned", "player"]);
    p.nodes[0].r = Quat::from_rotation_y(0.4).to_array();
    p.nodes[1] = NodeRec { parent: 0, r: Quat::from_rotation_y(0.5).to_array(), t: [0., 0., 2.], ..p.nodes[1] };
    p.volumes = vec![VolumeRec { name: 1, node: 1, kind: 1, min: [1., 2., 3.], max: [1., 2., 3.] }];
    let (at, yaw) = level::spawn_pose(&p, "player").unwrap();
    assert_eq!(at, Vec3::new(1.0, 2.0, 3.0));
    assert!((yaw - 0.9).abs() < 1e-5, "{yaw}");
    assert!(level::spawn_pose(&p, "nobody").is_err());
}
