use glam::Vec3;

use super::hands::{next_owned, switch};
use super::{Booms, Cues};
use crate::combat::{Blast, Flash, Shake};
use crate::physics::{Bodies, BodiesConfig};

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
