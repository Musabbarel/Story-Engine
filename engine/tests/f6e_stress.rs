//! Public-API NPC regressions. Run ignored cases separately to reproduce defects.
use glam::Vec3;
use serde_json::json;
use story_engine::core::names::Names;
use story_engine::{
    combat::{Damage, NOBODY, Outcome},
    core::{
        error::Errors,
        event::EventQueue,
        measure::{CountingAlloc, section_begin, section_end},
        pool::WhenFull,
    },
    npc::*,
    physics::{
        Bodies, BodiesConfig, BodyDesc, Character, CharacterConfig, Collider, Impact, Pose, Scene, Shape, StaticWorld,
        Triangle,
    },
    story::{Story, StoryEvent},
};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;
const NAMES: Names<'static> = Names {
    characters: &[CharacterNames {
        name: "guard",
        actions: &[("idle", 1.), ("walk", 1.), ("turn", 1.), ("talk", 1.), ("run", 1.), ("hit", 0.5)],
    }],
    ..Names::NONE
};
const MAP: &str = r#"(points:[(name:"a",at:(0,0,0)),(name:"b",at:(0,0,-6))],links:[("a","b")])"#;
const WALK: &str = r#"(character:"guard",start:"a",walk_speed:2.0,health:10,attack:(range:1,every:1),look:(distance:5,angle:1.5707964),sight:(distance:5,angle:1.5707964),route:(mode:Loop,stops:[(point:"b"),(point:"a")]))"#;
const IDLE: &str = r#"(character:"guard",start:"a")"#;

fn errors(e: Errors, code: &str) {
    assert!(!e.is_empty());
    for err in e {
        let s = err.to_string();
        assert!(s.starts_with(code), "{s}");
        let l: Vec<_> = s.lines().collect();
        assert_eq!(l.len(), 4, "{s}");
        assert!(l[1].starts_with("  ölçülen: ") && l[1].contains("   sınır: ") && l[2].starts_with("  düzelt: "));
        assert_eq!(l[3], format!("  bilgi: story-engine explain {code}"));
    }
}
#[test]
fn malformed() {
    errors(NpcSet::load_dir("src/npc", &NAMES, &[]).err().unwrap(), "E1050");
    errors(NpcSet::load_dir("Cargo.toml/no-directory", &NAMES, &[]).err().unwrap(), "E1050");
    for (map, file, code) in [
        (MAP.into(), "(".into(), "E1051"),
        (MAP.replace("\"a\",\"b\"", "\"a\",\"bb\""), WALK.into(), "E1052"),
        (MAP.into(), WALK.replace("point:\"b\"", "point:\"bb\""), "E1052"),
        (MAP.replace("name:\"b\"", "name:\"a\"").replace("(\"a\",\"b\")", ""), WALK.replace("\"b\"", "\"a\""), "E1053"),
        (MAP.replace("-6", "NaN"), WALK.into(), "E1053"),
        (MAP.into(), WALK.replace("2.0", "NaN"), "E1053"),
        (MAP.into(), WALK.replace("health:10", "health:-1"), "E1053"),
        (MAP.into(), WALK.replace("(point:\"b\"),(point:\"a\")", ""), "E1053"),
    ] {
        errors(NpcSet::parse(&map, &[("g", &file)], &NAMES, &[]).err().unwrap(), code)
    }
    let ids: Vec<_> = (0..17).map(|i| i.to_string()).collect();
    let files: Vec<_> = ids.iter().map(|s| (s.as_str(), WALK)).collect();
    assert!(NpcSet::parse(MAP, &files[..16], &NAMES, &[]).is_ok());
    errors(NpcSet::parse(MAP, &files, &NAMES, &[]).err().unwrap(), "E1054");
}
#[test]
fn duplicate_actor() {
    errors(
        NpcSet::parse(MAP, &[("g", WALK), ("g", IDLE)], &NAMES, &[]).err().expect("ambiguous actor accepted"),
        "E1053",
    );
}

struct Sim {
    n: Npcs,
    b: Bodies,
    w: StaticWorld,
    input: NpcInput,
    q: EventQueue<Impact>,
}
fn slab(at: Vec3, half: Vec3) -> Collider {
    Collider::new(1, Shape::cuboid(half).unwrap(), Pose::at(at))
}
fn floor(extra: &[Collider]) -> StaticWorld {
    let [a, b, c, d] = [(-20., -20.), (-20., 20.), (20., 20.), (20., -20.)].map(|(x, z)| Vec3::new(x, 0., z));
    StaticWorld::build(&[Triangle::new(a, b, c), Triangle::new(a, c, d)], extra)
}
impl Sim {
    fn new(map: &str, file: &str) -> Self {
        let mut b = Bodies::new(BodiesConfig { bodies: 8, contacts: 32, ..Default::default() });
        let mut n = Npcs::new(NpcSet::parse(map, &[("g", file)], &NAMES, &[]).unwrap(), &mut b).unwrap();
        n.log = false;
        Self {
            n,
            b,
            w: floor(&[]),
            input: NpcInput { player: Vec3::X * 9., view: Vec3::ZERO, view_dir: Vec3::NEG_Z },
            q: EventQueue::new(64, WhenFull::RecycleOldest),
        }
    }
    fn walk() -> Self {
        Self::new(MAP, WALK)
    }
    fn tick(&mut self) {
        self.b.step(&self.w, &mut self.q);
        self.q.drain().for_each(drop);
        self.n.step(&self.w, &mut self.b, &self.input);
    }
    fn run(&mut self, count: usize) -> Vec<NpcEvent> {
        let mut out = vec![];
        for _ in 0..count {
            self.tick();
            out.extend(self.n.events.drain())
        }
        out
    }
    fn hit(&mut self, amount: f32) -> Outcome {
        let target = Bodies::object(self.n.body(0).unwrap());
        self.n.damage(
            &Damage { source: NOBODY, target, amount, point: Vec3::ZERO, direction: Vec3::X, impulse: 0., kind: 0 },
            &mut self.b,
        )
    }
    fn state(&mut self, i: usize) {
        match i {
            0 => self.n.idle(0),
            1 => self.n.follow_route(0),
            2 => self.n.go_to(0, 1),
            3 => self.n.talk(0, Target::Player),
            4 => self.n.react(0, "hit"),
            5 => self.n.follow(0, Target::Player),
            6 => self.n.flee(0, Target::Player),
            7 => self.n.attack(0, Target::Player),
            8 => self.n.disable(0),
            _ => unreachable!(),
        }
    }
    fn restore(&mut self, s: &NpcsSave) {
        self.n.restore(s, &self.w, &mut self.b).unwrap()
    }
}
const B: NpcEvent = NpcEvent::Arrived { npc: 0, point: 1 };
#[test]
fn disconnected_in_clear_space() {
    let mut s = Sim::new(&MAP.replace(r#"("a","b")"#, ""), WALK);
    let issues = s.n.check(Scene { world: &s.w, moving: s.b.colliders() });
    let events = s.run(2);
    if events.contains(&NpcEvent::Unreachable { npc: 0, point: 1 }) {
        errors(issues.unwrap_err(), "E1055");
    }
}
#[test]
fn disconnected_and_single_stop() {
    let mut s = Sim::new(&MAP.replace("(\"a\",\"b\")", ""), WALK);
    s.w = floor(&[slab(Vec3::new(0., 1., -3.), Vec3::new(5., 1., 0.1))]);
    errors(s.n.check(Scene { world: &s.w, moving: s.b.colliders() }).unwrap_err(), "E1055");
    assert!(s.run(2).contains(&NpcEvent::Unreachable { npc: 0, point: 1 }));
    for mode in ["Once", "PingPong", "Loop"] {
        let mut s = Sim::new(MAP, &WALK.replace(",(point:\"a\")", "").replace("Loop", mode));
        let e = s.run(220);
        assert!(e.contains(&B));
        assert_eq!(e.contains(&NpcEvent::RouteDone { npc: 0 }), mode == "Once");
    }
}
#[test]
fn kerb_and_ramp() {
    for ramp in [false, true] {
        let mut s = Sim::walk();
        if ramp {
            let [a, b, c, d] =
                [(-3., 0.6, -6.), (-3., 0., 0.), (3., 0., 0.), (3., 0.6, -6.)].map(|(x, y, z)| Vec3::new(x, y, z));
            s = Sim::new(&MAP.replace("0,0,-6", "0,0.6,-6"), WALK);
            s.w = StaticWorld::build(&[Triangle::new(a, b, c), Triangle::new(a, c, d)], &[]);
        } else {
            s.w = floor(&[slab(Vec3::new(0., 0.075, -3.), Vec3::new(3., 0.075, 1.))]);
        }
        s.run(95);
        let p = s.n.position(0);
        assert!(p.y > if ramp { 0.2 } else { 0.12 }, "{p:?}");
        assert!(s.run(150).contains(&B), "{:?}", s.n.position(0));
    }
}
#[test]
fn door_and_permanent_wall() {
    let mut s = Sim::walk();
    s.n.block_link(0, 1, true);
    let saved = s.n.save();
    s.n.block_link(0, 1, false);
    s.restore(&saved);
    let e = s.run(200);
    assert_eq!(e.iter().filter(|&&v| v == NpcEvent::Unreachable { npc: 0, point: 1 }).count(), 2);
    assert_eq!(s.n.position(0).z, 0.);
    s.n.block_link(0, 1, false);
    assert!(s.run(400).contains(&B));
    let mut s = Sim::walk();
    s.w = floor(&[slab(Vec3::new(0., 1., -3.), Vec3::new(5., 1., 0.1))]);
    let e = s.run(650);
    assert!(
        e.contains(&NpcEvent::Stuck { npc: 0 })
            && e.contains(&NpcEvent::Unreachable { npc: 0, point: 1 })
            && !e.contains(&B),
        "{e:?}"
    );
    assert!(s.n.position(0).z > -3.);
}
#[test]
fn moving_box() {
    let mut s = Sim::walk();
    let pose = |x| Pose::at(Vec3::new(x, 1., -3.));
    let h = s.b.spawn(&BodyDesc::kinematic(Shape::cuboid(Vec3::new(1., 1., 0.2)).unwrap(), pose(0.))).unwrap();
    s.run(115);
    assert!(s.n.position(0).z > -3.);
    for i in 1..=60 {
        s.b.move_kinematic(h, pose(i as f32 / 20.));
        s.tick()
    }
    assert!(s.run(300).contains(&B));
}
#[test]
fn player_in_corridor() {
    let mut s = Sim::walk();
    s.w = floor(&[-1., 1.].map(|x| slab(Vec3::new(x, 1., -3.), Vec3::new(0.5, 1., 6.))));
    s.input.player = Vec3::NEG_Z * 3.;
    let player =
        Character::new(CharacterConfig { radius: 0.35, ..Default::default() }, s.input.player, &mut s.b).unwrap();
    for _ in 0..400 {
        s.tick();
        let p = s.n.position(0);
        assert!(p.z > -3. && p.distance(s.input.player) >= 0.69, "{p:?}");
    }
    s.b.despawn(player.body());
    s.input.player = Vec3::X * 9.;
    assert!(s.run(400).contains(&B));
}

fn bind(s: &mut Sim) {
    let story = Story::from_sources(&[
        ("story.ron", r#"(actors:[(id:"g",name:"guard")],points:["b"],animations:["hit"])"#),
        ("lang/en.ron", r#"{"guard":"Guard"}"#),
    ])
    .unwrap();
    s.n.bind(&story).unwrap();
}
const LINE: StoryEvent = StoryEvent::Subtitle { actor: Some(0), line: 0, page: 0, show_name: true };
const MOVE: StoryEvent = StoryEvent::Move { actor: 0, point: 0, seconds: 0. };
const HIT: StoryEvent = StoryEvent::Anim { actor: 0, anim: 0 };
#[test]
fn simultaneous_story_events() {
    for end_early in [true, false] {
        let mut s = Sim::walk();
        bind(&mut s);
        s.input.player = Vec3::X * 4.;
        for event in [MOVE, StoryEvent::DialogueStart(0), LINE, HIT, LINE] {
            s.n.handle(&event)
        }
        s.tick();
        assert_eq!(s.n.action_name(0, s.n.anim(0).action), "hit");
        assert!(s.n.anim(0).look.is_some());
        if end_early {
            s.n.handle(&StoryEvent::DialogueEnd(0))
        }
        s.run(29);
        if !end_early {
            assert_eq!(s.n.state(0), State::Talk(Target::Player));
            s.tick();
            assert!(s.n.anim(0).look.is_some());
            s.n.handle(&StoryEvent::DialogueEnd(0));
        }
        assert_eq!(s.n.state(0), State::GoTo(1));
        assert!(s.run(250).contains(&B));
        assert_eq!(s.n.state(0), State::Idle);
        s.n.follow_route(0);
        s.n.talk(0, Target::Player);
        s.n.react(0, "hit");
        s.n.end_talk(0);
        s.run(30);
        assert_eq!(s.n.state(0), State::Route);
        assert!(s.run(300).contains(&NpcEvent::Arrived { npc: 0, point: 0 }));
    }
}
#[test]
fn move_supersedes_talk_and_reaction() {
    let mut s = Sim::walk();
    bind(&mut s);
    for event in [StoryEvent::DialogueStart(0), LINE, HIT, MOVE, StoryEvent::DialogueEnd(0)] {
        s.n.handle(&event)
    }
    assert_eq!(s.n.state(0), State::GoTo(1));
    assert!(s.run(250).contains(&B));
}
#[test]
fn damage_in_every_state() {
    for i in 0..9 {
        let mut s = Sim::walk();
        s.state(i);
        let state = s.n.state(0);
        assert_eq!(s.hit(1.), Outcome::Hurt);
        assert_eq!(s.n.state(0), state);
        let h = s.n.body(0).unwrap();
        assert_eq!(s.hit(9.), Outcome::Died);
        assert!(s.b.get(h).is_none() && s.n.body(0).is_none());
        s.n.follow_route(0);
        s.n.react(0, "hit");
        assert_eq!(s.run(32), [NpcEvent::Died { npc: 0 }]);
        assert_eq!(s.n.state(0), State::Disabled);
        let save = s.n.save();
        s.restore(&save);
        s.tick();
        assert!(s.n.body(0).is_none());
    }
}
#[test]
fn outside_despawn_does_not_move_replacement() {
    let mut s = Sim::walk();
    s.tick();
    let old = s.n.body(0).unwrap();
    s.b.despawn(old);
    let at = Vec3::new(5., 2., 0.);
    let h = s.b.spawn(&BodyDesc::kinematic(Shape::cuboid(Vec3::splat(0.1)).unwrap(), Pose::at(at))).unwrap();
    s.run(60);
    assert_eq!(s.b.get(h).unwrap().center(), at);
    assert_eq!(Bodies::object(h), Bodies::object(old));
    let damage = Damage {
        source: NOBODY,
        target: Bodies::object(h),
        amount: 10.,
        point: at,
        direction: Vec3::X,
        impulse: 0.,
        kind: 0,
    };
    assert_eq!(s.n.damage(&damage, &mut s.b), Outcome::Ignored);
    assert!(s.n.npc_of(Bodies::object(h)).is_none());
}
#[test]
fn perception_boundaries() {
    for (pos, wall, expected) in [
        (Vec3::NEG_Z * 5., false, true),
        (Vec3::NEG_Z * 5.001, false, false),
        (Vec3::X * 4., false, true),
        (Vec3::new(4., 0., 0.01), false, false),
        (Vec3::NEG_Z * 4., true, false),
    ] {
        let mut s = Sim::walk();
        s.n.idle(0);
        if wall {
            s.w = floor(&[slab(Vec3::new(0., 1., -2.), Vec3::new(3., 1., 0.1))]);
        }
        s.run(11);
        // Align the two eyes so the 3D distance is exactly the horizontal range.
        s.input.player = pos + Vec3::Y * (s.n.position(0).y + 1.8 * 0.9 - 1.6);
        assert_eq!(s.run(1).contains(&NpcEvent::Saw { npc: 0 }), expected, "{pos:?} wall={wall}");
    }
}
#[test]
fn near_far_progress() {
    let (mut a, mut b) = (Sim::walk(), Sim::walk());
    b.input.view = Vec3::Y * 50.;
    // One 10 Hz update at 2 m/s spans 0.2 m. Compare only common tick boundaries.
    for i in 1..=28 {
        a.run(6);
        b.run(6);
        let (p, q) = (a.n.position(0), b.n.position(0));
        assert!((p.z - q.z).abs() < 0.2, "step {} {p:?} {q:?}", i * 6);
    }
    for s in [&mut a, &mut b] {
        assert!(s.run(40).contains(&B));
    }
}
fn identical(a: &mut Sim, b: &mut Sim, steps: usize) {
    for tick in 0..steps {
        a.tick();
        b.tick();
        assert_eq!(
            a.n.position(0).to_array().map(f32::to_bits),
            b.n.position(0).to_array().map(f32::to_bits),
            "tick {tick}"
        );
        assert_eq!(a.n.events.drain().collect::<Vec<_>>(), b.n.events.drain().collect::<Vec<_>>());
        assert_eq!(a.n.state(0), b.n.state(0));
        let bits = |x: Anim| {
            (x.action, x.attack, x.rate.to_bits(), x.yaw.to_bits(), x.look.map(|v| v.to_array().map(f32::to_bits)))
        };
        assert_eq!(bits(a.n.anim(0)), bits(b.n.anim(0)), "tick {tick}");
    }
    assert_eq!(ron::to_string(&a.n.save()).unwrap(), ron::to_string(&b.n.save()).unwrap());
}
#[test]
fn replay() {
    let (mut a, mut b) = (Sim::walk(), Sim::walk());
    identical(&mut a, &mut b, 500);
    for i in [3, 4, 2, 5, 7, 6] {
        a.state(i);
        b.state(i);
        identical(&mut a, &mut b, 65)
    }
}
fn resume(i: usize) {
    let (mut a, mut b) = (Sim::walk(), Sim::walk());
    a.state(i);
    a.run(15);
    let old = b.n.body(0).unwrap();
    b.restore(&ron::from_str(&ron::to_string(&a.n.save()).unwrap()).unwrap());
    assert!(b.b.get(old).is_none());
    identical(&mut a, &mut b, 60);
}
#[test]
fn save_all_states() {
    for i in 0..9 {
        resume(i)
    }
}
#[test]
fn invalid_saves_are_atomic() {
    let mut s = Sim::walk();
    s.tick();
    let raw = serde_json::to_value(s.n.save()).unwrap();
    for (path, value) in [
        ("/points/0", json!("other")),
        ("/npcs/0/name", json!("other")),
        ("/npcs/0/mind/path", json!([254])),
        ("/npcs/0/mind/route", json!(255)),
        ("/npcs/0/mind/state", json!({"GoTo":255})),
    ] {
        let mut v = raw.clone();
        *v.pointer_mut(path).unwrap() = value;
        let save = serde_json::from_value(v).unwrap();
        errors(s.n.restore(&save, &s.w, &mut s.b).unwrap_err().into(), "E1056");
        assert_eq!(serde_json::to_value(s.n.save()).unwrap(), raw);
    }
}
fn hostile(s: &mut Sim, path: &str, value: serde_json::Value) {
    let mut raw = serde_json::to_value(s.n.save()).unwrap();
    *raw.pointer_mut(path).unwrap() = value;
    let save = serde_json::from_value(raw).unwrap();
    match s.n.restore(&save, &s.w, &mut s.b) {
        Err(e) => errors(e.into(), "E1056"),
        Ok(()) => {
            s.tick();
            panic!("accepted {path}")
        }
    }
}
#[test]
fn absent_route() {
    hostile(&mut Sim::new(MAP, IDLE), "/npcs/0/mind/state", json!("Route"))
}
#[test]
fn step_overflow() {
    hostile(&mut Sim::walk(), "/step", json!(u64::MAX))
}
#[test]
fn look_overflow() {
    let mut s = Sim::walk();
    s.input.player = Vec3::NEG_Z * 4.;
    hostile(&mut s, "/npcs/0/mind/look_for", json!(u32::MAX))
}
#[test]
fn allocations() {
    let mut s = Sim::walk();
    s.run(15);
    for i in 0..900 {
        if i == 450 {
            s.input.view = Vec3::Y * 50.
        }
        section_begin();
        s.tick();
        s.n.events.drain().for_each(drop);
        let count = section_end();
        assert_eq!(count, 0, "step {i}");
    }
}

#[test]
fn long_route() {
    let file = WALK.replace("Loop", "Once").replace(r#"(point:"b"),(point:"a")"#, &r#"(point:"a"),"#.repeat(257));
    match NpcSet::parse(MAP, &[("g", &file)], &NAMES, &[]) {
        Err(e) => errors(e, "E1054"),
        Ok(_) => {
            let mut s = Sim::new(MAP, &file);
            assert!(s.run(260).contains(&NpcEvent::RouteDone { npc: 0 }));
        }
    }
}

#[test]
fn nested_dialogue_save() {
    let (mut a, mut b) = (Sim::walk(), Sim::walk());
    bind(&mut a);
    bind(&mut b);
    for e in [StoryEvent::DialogueStart(0), LINE, StoryEvent::DialogueStart(1), LINE] {
        a.n.handle(&e)
    }
    b.restore(&a.n.save());
    for s in [&mut a, &mut b] {
        s.n.handle(&StoryEvent::DialogueEnd(1));
        assert_eq!(s.n.state(0), State::Talk(Target::Player));
        s.n.handle(&StoryEvent::DialogueEnd(0));
        assert_eq!(s.n.state(0), State::Route);
    }
}

#[test]
fn save_during_fall() {
    let (mut a, mut b) = (Sim::walk(), Sim::walk());
    // Remove the floor after spawning both actors.
    a.w = StaticWorld::build(&[], &[]);
    b.w = StaticWorld::build(&[], &[]);
    a.run(8);
    assert!(a.n.position(0).y < 0.);
    b.restore(&a.n.save());
    identical(&mut a, &mut b, 10);
}

#[test]
fn hurt_interrupts_talk() {
    let mut s = Sim::new(MAP, &WALK.replace("health:10", r#"health:10,reactions:[(on:Hurt,do:React("hit"))]"#));
    s.n.talk(0, Target::Player);
    assert_eq!(s.hit(2.), Outcome::Hurt);
    assert!(matches!(s.n.state(0), State::React { .. }));
    s.run(30);
    assert_eq!(s.n.state(0), State::Talk(Target::Player));
    s.n.end_talk(0);
    assert_eq!(s.n.state(0), State::Route);
}

#[test]
fn loop_order_near_and_far() {
    let expected = [1, 0, 1, 0];
    for far in [false, true] {
        let mut s = Sim::walk();
        if far {
            s.input.view = Vec3::X * 60.;
        }
        let mut arrivals = vec![];
        for _ in 0..1000 {
            s.tick();
            let z = s.n.position(0).z;
            for e in s.n.events.drain() {
                if let NpcEvent::Arrived { point, .. } = e {
                    let goal = if point == 1 { -6. } else { 0. };
                    assert!((z - goal).abs() <= 0.03);
                    arrivals.push(point);
                }
            }
            if arrivals.len() == 4 {
                break;
            }
        }
        assert_eq!(arrivals, expected);
    }
}

#[test]
fn external_removal_then_reload() {
    let mut s = Sim::walk();
    s.run(10);
    let h = s.n.body(0).unwrap();
    let saved = s.n.save();
    s.b.despawn(h);
    s.run(10);
    assert!(s.b.get(h).is_none());
    s.restore(&saved);
    assert!(s.b.get(s.n.body(0).unwrap()).is_some());
    assert!(s.run(210).contains(&B));
}

#[test]
fn interrupted_wait() {
    let mut s = Sim::new(
        MAP,
        &WALK.replace(r#"(point:"b")"#, r#"(point:"a",wait:2)"#).replace(r#",(point:"a")"#, r#",(point:"b")"#),
    );
    assert!(s.run(10).contains(&NpcEvent::Arrived { npc: 0, point: 0 }));
    s.n.talk(0, Target::Player);
    s.tick();
    s.n.end_talk(0);
    s.run(60);
    assert_eq!(s.n.position(0).z, 0.);
}
