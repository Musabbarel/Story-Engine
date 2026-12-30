use super::*;
use crate::core::names::Names;
use crate::core::{event::EventQueue, measure, pool::WhenFull};
use glam::Vec4;

fn bone(name: &str, parent: Option<usize>) -> Bone {
    Bone { name: name.into(), parent, rest: Transform::IDENTITY, inverse_bind: Mat4::IDENTITY }
}
fn rig() -> Skeleton {
    let mut child = bone("head", Some(0));
    child.rest.translation = Vec3::X;
    child.inverse_bind = Mat4::from_translation(-Vec3::X);
    Skeleton::new(
        vec![bone("neck", None), child],
        vec![Socket { name: "hand_r".into(), bone: 1, offset: Mat4::from_translation(Vec3::X) }],
    )
    .unwrap()
}
fn constant(rig: &Skeleton, x: f32) -> Clip {
    let mut k = vec![Tracks::default(); 2];
    k[0].translation.push((0.0, x * Vec3::X));
    k[1].translation.push((0.0, Vec3::X + x * Vec3::Y));
    Clip::new(rig, 1.0, &k).unwrap()
}
fn queue() -> EventQueue<AnimEvent> {
    EventQueue::new(64, WhenFull::Reject)
}
fn skin(rows: &[SkinMatrix], pos: Vec3, influences: &[(usize, f32)]) -> Vec3 {
    influences
        .iter()
        .map(|&(i, w)| Vec3::from_array(rows[i].map(|r| Vec4::from_array(r).dot(pos.extend(1.0)))) * w)
        .sum()
}
#[test]
fn known_pose_compression_seek_and_socket() {
    let s = rig();
    let mut k = vec![Tracks::default(); 2];
    let q = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    for t in [0.0, 0.5, 1.0] {
        k[0].translation.push((t, Vec3::X * t * 2.0));
        k[0].rotation.push((t, if t == 0.0 { Quat::IDENTITY } else { -q }));
        k[0].scale.push((t, Vec3::ONE));
        k[1].translation.push((t, Vec3::X));
    }
    let c = Clip::new(&s, 1.0, &k).unwrap();
    let stats = c.compression();
    assert!(stats.packed_bytes < stats.source_bytes);
    assert!(stats.max_joint_error_mm < 0.001);
    let a = Character::parse("x", r#"(actions:[(name:"a",clip:"c")])"#, &[("c", &c)], &[]).unwrap();
    let mut p = Player::new(1, a.action("a").unwrap());
    let mut out = Palette::default();
    let world = Mat4::from_translation(Vec3::Z);
    let mut worst = 0.0_f32;
    for n in (0..=120).rev() {
        let t = n as f32 / 120.0;
        p.seek(n as f64 / 120.0);
        p.render(1.0, &mut out);
        let rot = Quat::IDENTITY.lerp(-q, (t * 2.0).min(1.0));
        let expected = Vec3::X * (2.0 * t) + rot * Vec3::X;
        worst = worst.max(1000.0 * skin(out.rows(), Vec3::X, &[(1, 1.0)]).distance(expected));
        let socket = out.socket_world(world, s.socket("hand_r").unwrap()).transform_point3(Vec3::ZERO);
        let cpu = skin(out.rows(), 2.0 * Vec3::X, &[(0, 0.25), (1, 0.75)]) + Vec3::Z;
        assert!(socket.distance(cpu) < 1e-6);
        if n == 60 {
            assert!(socket.distance(Vec3::new(1.0, 2.0, 1.0)) < 1e-6)
        }
    }
    assert!(worst <= stats.max_joint_error_mm + 0.001, "{worst}");
}

#[test]
fn random_events_against_unit_walk() {
    let s = rig();
    let c = constant(&s, 0.0);
    let a = Character::parse(
        "x",
        r#"(actions:[(name:"a",clip:"c",loop:true,events:[
        (time:0.0,event:"a"),(time:0.25,event:"b"),(time:0.75,event:"c")])])"#,
        &[("c", &c)],
        &["a", "b", "c"],
    )
    .unwrap();
    let mut player = Player::new(42, a.action("a").unwrap());
    let mut events = queue();
    let mut seed = 0x6677_8844u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed
    };
    let mut pos = 0_i32;
    for i in 0..100_000 {
        if random() % 19 == 0 {
            pos = (random() % 60) as i32;
            player.seek(pos as f64 / 60.0);
            assert!(events.is_empty());
        }
        let delta = (random() % 401) as i32 - 200;
        player.set_speed(delta as f64);
        player.step([Update::Full, Update::Hold10, Update::Interpolate10][(i / 97) % 3], &mut events);
        let mut actual = events.drain();
        for _ in 0..delta.abs() {
            pos = (pos + delta.signum()).rem_euclid(60);
            let event = match pos {
                0 => 0,
                15 => 1,
                45 => 2,
                _ => continue,
            };
            assert_eq!(actual.next(), Some(AnimEvent { character: 42, event }), "step {i}");
        }
        assert_eq!(actual.next(), None);
    }
    assert_eq!(events.stats().dropped(), 0);
}
#[test]
fn one_shot_ends_and_reverses() {
    let s = rig();
    let c = constant(&s, 0.0);
    let a = Character::parse(
        "x",
        r#"(actions:[(name:"a",clip:"c",speed:-60.0,events:[
        (time:0.0,event:"a"),(time:0.18,event:"b"),(time:1.0,event:"c")])])"#,
        &[("c", &c)],
        &["a", "b", "c"],
    )
    .unwrap();
    let mut p = Player::new(1, a.action("a").unwrap());
    let mut q = queue();
    for speed in [-60.0, -60.0, 0.0, 120.0, 1.0] {
        p.set_speed(speed);
        p.step(Update::Hold10, &mut q)
    }
    assert_eq!(q.drain().map(|e| e.event).collect::<Vec<_>>(), [1, 0, 1, 2]);
}
#[test]
fn interruption_mask_and_allocations() {
    let s = rig();
    let a = constant(&s, 0.0);
    let b = constant(&s, 1.0);
    let c = constant(&s, -1.0);
    let data = Character::parse(
        "x",
        r#"(actions:[(name:"a",clip:"a"),(name:"b",clip:"b",fade:1.0),(name:"c",clip:"c",fade:1.0)])"#,
        &[("a", &a), ("b", &b), ("c", &c)],
        &[],
    )
    .unwrap();
    let mut p = Player::new(1, data.action("a").unwrap());
    let mut q = queue();
    let mut out = Palette::default();
    let mut last = Vec3::X + Vec3::Y;
    let mut jump = 0.0f32;
    measure::section_begin();
    p.play(data.action("b").unwrap());
    p.layer(data.action("b"), 2, 1.0);
    for i in 0..90 {
        if i == 30 {
            p.play(data.action("c").unwrap())
        }
        p.step(Update::Full, &mut q);
        p.render(1.0, &mut out);
        let point = skin(out.rows(), Vec3::X, &[(1, 1.0)]);
        jump = jump.max(point.distance(last));
        assert_eq!(point.y, 1.0);
        last = point;
    }
    assert_eq!(measure::section_end(), 0);
    assert!((jump - 0.025).abs() < 1e-6, "{jump}");
    assert!(last.x.abs() < 1e-6);
}
#[test]
fn look_limits_and_smoothing() {
    let s = rig();
    let c = constant(&s, 0.0);
    let a = Character::parse("x", r#"(actions:[(name:"a",clip:"c")])"#, &[("c", &c)], &[]).unwrap();
    let mut p = Player::new(0, a.action("a").unwrap());
    p.look = Some(LookAt {
        neck: 0,
        head: 1,
        direction: Vec3::new(-1.0, 2.0, -0.1),
        yaw_limit: 0.5,
        pitch_limit: 0.25,
        response: 8.0,
    });
    let mut out = Palette::default();
    let mut q = queue();
    for i in 0..180 {
        p.step(Update::Full, &mut q);
        p.render(1.0, &mut out);
        let dir = skin(out.rows(), -Vec3::Z, &[(1, 1.0)]) - skin(out.rows(), Vec3::ZERO, &[(1, 1.0)]);
        let yaw = (-dir.x).atan2(-dir.z);
        let pitch = dir.y.asin();
        assert!(yaw <= 0.50001 && pitch <= 0.25001);
        if i == 0 {
            assert!(yaw > 0.0 && yaw < 0.1)
        }
        if i == 179 {
            assert!(yaw > 0.4999 && pitch > 0.2499)
        }
    }
}
#[test]
fn validation_and_suggestions() {
    let check = |bones| Skeleton::new(bones, vec![]).err().unwrap().info.code;
    assert_eq!(check(vec![bone("a", None); 49]), "E0650");
    assert_eq!(check(vec![bone("a", Some(1)), bone("b", Some(0))]), "E0651");
    assert_eq!(check(vec![bone("a", Some(1)), bone("b", None)]), "E0651");
    assert_eq!(check(vec![bone("a", None); 2]), "E0652");
    let mut b = bone("a", None);
    b.rest.translation.x = f32::NAN;
    assert_eq!(check(vec![b]), "E0652");
    let s = rig();
    let mut t = vec![Tracks::default(); 2];
    t[0].scale = vec![(0.0, Vec3::ONE); 2];
    assert_eq!(Clip::new(&s, 1.0, &t).err().unwrap().info.code, "E0653");
    assert_eq!(Character::parse("x", "!", &[], &[]).err().unwrap()[0].info.code, "E0654");
    let c = constant(&s, 0.0);
    let errors = Character::parse(
        "x",
        r#"(actions:[(name:"a",clip:"wlk",fade:-1.0,events:[(time:-1.0,event:"fot")]),(name:"a",clip:"walk")])"#,
        &[("run", &c), ("walk", &c)],
        &["hit", "foot"],
    )
    .err()
    .unwrap();
    assert_eq!(errors.len(), 5);
    assert_eq!(errors[0].info.code, "E0655");
    assert_eq!(errors[1].info.code, "E0656");
    assert_eq!(errors[1].limit, "walk");
    assert_eq!(errors[3].limit, "foot");
}

#[test]
fn alpha_and_far_modes() {
    let s = rig();
    let mut tracks = vec![Tracks::default(); 2];
    tracks[0].translation = vec![(0.0, Vec3::ZERO), (1.0, Vec3::X)];
    let c = Clip::new(&s, 1.0, &tracks).unwrap();
    let a = Character::parse("x", r#"(actions:[(name:"go",clip:"go")])"#, &[("go", &c)], &[]).unwrap();
    let mut q = queue();
    let mut out = Palette::default();
    for (rate, steps, expected) in [
        (Update::Full, 1, 0.5 / 60.0),
        (Update::Hold10, 5, 0.0),
        (Update::Hold10, 7, 0.1),
        (Update::Interpolate10, 8, 2.5 / 60.0),
    ] {
        let mut p = Player::new(1, a.action("go").unwrap());
        for _ in 0..steps {
            p.step(rate, &mut q)
        }
        p.render(0.5, &mut out);
        assert!((out.rows()[0][0][3] - expected).abs() < 1e-6);
    }
}

#[test]
fn decimal_loop_endpoint_fires_on_exact_step() {
    let s = rig();
    let clip = Clip::new(&s, 0.9, &[Tracks::default(), Tracks::default()]).unwrap();
    let a = Character::parse(
        "guard",
        r#"(actions:[(name:"walk",clip:"walk",loop:true,events:[(time:0.9,event:"foot")])])"#,
        &[("walk", &clip)],
        &["foot"],
    )
    .unwrap();
    let mut p = Player::new(4, a.action("walk").unwrap());
    let mut q = queue();
    for i in 1..=108 {
        p.step(Update::Hold10, &mut q);
        assert_eq!(q.drain().count(), usize::from(i % 54 == 0));
    }
}

#[test]
fn a_sword_swing_driven_by_a_real_animation_hits_exactly_once() {
    use crate::combat::{ActionDef, Damage, ItemSet, Marker, Markers, Melee, NOBODY, Weapon, WeaponInput};
    use crate::physics::{Collider, Pose, Scene, Shape, StaticWorld};

    let s = rig();
    let c = constant(&s, 0.0);
    let character = Character::parse(
        "x",
        r#"(actions:[(name:"draw",clip:"c"),(name:"idle",clip:"c",loop:true),(name:"holster",clip:"c"),
        (name:"swing",clip:"c",speed:2.0,events:[(time:0.3,event:"hit_start"),(time:0.4,event:"foot"),
        (time:0.7,event:"hit_end")])])"#,
        &[("c", &c)],
        &["foot", "hit_start", "hit_end"],
    )
    .unwrap();
    let events = ["foot", "hit_start", "hit_end"];
    let clips = ["draw", "idle", "holster", "swing"].map(|n| character.clip_info(n, &events).unwrap());
    assert_eq!(clips[3].seconds, 0.5);
    assert_eq!(clips[3].markers, Markers::of(&[Marker::HitStart, Marker::HitEnd]));
    let times: Vec<_> = character.action("swing").unwrap().markers().collect();
    assert_eq!(times, [(0.15, 1), (0.2, 0), (0.35, 2)]);
    assert!(character.clip_info("swnig", &events).is_none());

    let text = r#"(model: "m", socket: "hand_r",
        clips: { "draw": "draw", "idle": "idle", "use": "swing", "holster": "holster" },
        use: Melee(damage: 40.0, kind: "blade", base: (0.0, 0.0, 0.0), tip: (0.0, 0.0, -1.0), radius: 0.05))"#;
    let names = Names { models: &["m"], sockets: &["hand_r"], clips: &clips, kinds: &["blade"], ..Names::NONE };
    let set = ItemSet::parse(&[("sword", "sword.ron", text)], &names).unwrap();
    let item = set.get("sword").unwrap();
    let ActionDef::Melee(def) = item.action else { panic!() };
    let mut weapon = Weapon::new(item, 1);
    let mut melee = Melee::new(def).unwrap();
    let world = StaticWorld::default();
    let target = [Collider::new(7, Shape::sphere(0.2).unwrap(), Pose::at(Vec3::new(0.0, 0.0, -0.8)))];
    let scene = Scene { world: &world, moving: &target };
    let mut player = Player::new(1, character.action("idle").unwrap());
    let mut anim = queue();
    let mut damage = EventQueue::<Damage>::new(8, WhenFull::Reject);
    let (mut hits, mut active) = (0, 0);
    for step in 0..180 {
        player.step(Update::Full, &mut anim);
        let mut markers = Markers::NONE;
        for e in anim.drain() {
            if let Some(m) = Marker::from_name(events[e.event]) {
                markers.insert(m);
            }
        }
        let input = WeaponInput { draw: step == 0, use_pressed: step == 90, markers, ..Default::default() };
        let out = weapon.step(item, input);
        if out.entered == Some(crate::combat::WeaponState::Using) {
            player.play(character.action("swing").unwrap());
        }
        active += u32::from(out.swinging);
        // The blade crosses the target in the middle of the swing.
        let angle = -1.5 + (step as f32 - 90.0) * 0.12;
        let tip = Quat::from_rotation_y(angle) * Vec3::NEG_Z;
        melee.step(scene, (Vec3::ZERO, tip), out.swing_started, out.swinging, NOBODY, &mut damage);
        hits += damage.drain().count();
    }
    // 0.15 s to 0.35 s of the clip.
    assert!((11..=14).contains(&active), "{active}");
    assert_eq!(hits, 1);
}
