use glam::Vec3;

use super::*;
use crate::combat::{Damage, NOBODY, Outcome};
use crate::core::error::Errors;
use crate::core::event::EventQueue;
use crate::core::measure;
use crate::core::names::Names;
use crate::core::pool::WhenFull;
use crate::physics::{
    Bodies, BodiesConfig, BodyDesc, Collider, Filter, ObjectId, Pose, Scene, Shape, StaticWorld, Triangle,
};
use crate::story::{Input, Space, Story};

const ACTIONS: [(&str, f32); 7] =
    [("idle", 1.0), ("walk", 1.0), ("run", 0.6), ("talk", 2.0), ("turn", 0.5), ("flinch", 0.5), ("study", 1.0)];
const CHARACTERS: [CharacterNames; 1] = [CharacterNames { name: "guard", actions: &ACTIONS }];
const NAMES: Names = Names { characters: &CHARACTERS, noises: &["shot"], ..Names::NONE };

fn points(list: &[(&str, f32, f32)], links: &[(&str, &str)]) -> String {
    let points: String = list.iter().map(|(n, x, z)| format!("(name:\"{n}\",at:({x:?},0.0,{z:?})),")).collect();
    let links: String = links.iter().map(|(a, b)| format!("(\"{a}\",\"{b}\"),")).collect();
    format!("(points:[{points}],links:[{links}])")
}

fn npc(start: &str, extra: &str) -> String {
    format!("(character:\"guard\",start:\"{start}\",{extra})")
}

fn route(mode: &str, stops: &[&str]) -> String {
    let stops: String = stops.iter().map(|s| format!("(point:\"{s}\"),")).collect();
    format!("route:(mode:{mode},stops:[{stops}]),")
}

fn npcs(points: &str, files: &[(&str, &str)]) -> (Npcs, Bodies) {
    let set = NpcSet::parse(points, files, &NAMES, &[]).unwrap_or_else(|e| panic!("{e:?}"));
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut n = Npcs::new(set, &mut bodies).unwrap();
    n.log = false;
    (n, bodies)
}

/// One game step in the order of docs/ai/physics.md.
fn step(n: &mut Npcs, bodies: &mut Bodies, world: &StaticWorld, input: &NpcInput) {
    bodies.step(world, &mut EventQueue::new(1, WhenFull::RecycleOldest));
    n.step(world, bodies, input);
}

fn floor() -> Vec<Triangle> {
    let [a, b, c, d] = [(-40.0, -40.0), (-40.0, 40.0), (40.0, 40.0), (40.0, -40.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    vec![Triangle::new(a, b, c), Triangle::new(a, c, d)]
}

/// A wall box from two corners on the ground, 2.5 m high.
fn wall(id: u32, (x0, z0): (f32, f32), (x1, z1): (f32, f32)) -> Collider {
    let half = Vec3::new((x1 - x0) * 0.5, 1.25, (z1 - z0) * 0.5);
    Collider::new(id, Shape::cuboid(half).unwrap(), Pose::at(Vec3::new((x0 + x1) * 0.5, 1.25, (z0 + z1) * 0.5)))
}

/// A player and a camera that see everything from far above the middle.
fn input() -> NpcInput {
    NpcInput { player: Vec3::new(30.0, 0.0, 30.0), view: Vec3::new(0.0, 5.0, 0.0), view_dir: Vec3::NEG_Y }
}

fn run(n: &mut Npcs, b: &mut Bodies, world: &StaticWorld, input: &NpcInput, steps: u32) -> Vec<(u32, NpcEvent)> {
    let mut events = Vec::new();
    for i in 0..steps {
        step(n, b, world, input);
        events.extend(n.events.drain().map(|e| (i, e)));
    }
    events
}

fn arrivals(events: &[(u32, NpcEvent)], npc: usize) -> Vec<(u32, u8)> {
    events
        .iter()
        .filter_map(|&(s, e)| match e {
            NpcEvent::Arrived { npc: n, point } if n == npc => Some((s, point)),
            _ => None,
        })
        .collect()
}

#[test]
fn route_timing_modes_and_facing() {
    let p = points(&[("a", 0.0, 0.0), ("b", 0.0, -7.0), ("c", 7.0, -7.0)], &[("a", "b"), ("b", "c")]);
    let world = StaticWorld::build(&floor(), &[]);
    for (mode, order) in [("Loop", [1, 2, 0, 1]), ("PingPong", [1, 2, 1, 0])] {
        let stops = r#"route:(mode:MODE,stops:[(point:"a"),(point:"b",wait:2.0,face:1.5),(point:"c")])"#;
        let (mut n, mut b) = npcs(&p, &[("g", &npc("a", &stops.replace("MODE", mode)))]);
        let events = run(&mut n, &mut b, &world, &input(), 2400);
        let got = arrivals(&events, 0);
        assert_eq!(got[1..5].iter().map(|a| a.1).collect::<Vec<_>>(), order, "{mode}");
        // 7 m at 1.4 m/s is 300 steps; the turn at the start and the arrival add a little.
        let first = got[1].0;
        assert!((300..330).contains(&first), "{first}");
        let second = got[2].0 - first;
        assert!((420..460).contains(&second), "2 s wait and 7 m: {second}");
    }
    let once = r#"route:(mode:Once,stops:[(point:"b",face:1.5)])"#;
    let (mut n, mut b) = npcs(&p, &[("g", &npc("a", once))]);
    let events = run(&mut n, &mut b, &world, &input(), 600);
    assert!(events.iter().any(|e| e.1 == NpcEvent::RouteDone { npc: 0 }));
    assert_eq!(n.state(0), State::Idle);
    assert!(n.position(0).distance(Vec3::new(0.0, 0.0, -7.0)) < 0.05, "{}", n.position(0));
}

#[test]
fn arrival_is_exact_at_10_hz_and_matches_walls() {
    let p = points(&[("a", 0.0, 0.0), ("b", 0.0, -9.0)], &[("a", "b")]);
    let (mut n, mut b) = npcs(&p, &[("g", &npc("a", &route("Once", &["b"])))]);
    let world = StaticWorld::build(&floor(), &[]);
    let far = NpcInput { view: Vec3::new(200.0, 0.0, 0.0), view_dir: Vec3::X, ..input() };
    let events = run(&mut n, &mut b, &world, &far, 600);
    let at = arrivals(&events, 0)[0].0;
    assert!((380..420).contains(&at), "{at}");
    assert!(n.position(0).distance(Vec3::new(0.0, 0.0, -9.0)) < 0.05, "{}", n.position(0));
}

struct Random(u64);
impl Random {
    fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (self.0 >> 40) as f32 / (1 << 24) as f32
    }
}

#[test]
fn no_wall_crossing_in_random_rooms() {
    let mut rng = Random(7);
    let mut crossed = 0;
    for _room in 0..10 {
        let mut walls = vec![
            wall(1, (-8.2, -8.2), (8.2, -8.0)),
            wall(2, (-8.2, 8.0), (8.2, 8.2)),
            wall(3, (-8.2, -8.0), (-8.0, 8.0)),
            wall(4, (8.0, -8.0), (8.2, 8.0)),
        ];
        for k in 0..8 {
            let (x, z) = (rng.unit() * 12.0 - 6.0, rng.unit() * 12.0 - 6.0);
            let long = 1.0 + rng.unit() * 4.0;
            let size = if k % 2 == 0 { (long, 0.2) } else { (0.2, long) };
            walls.push(wall(5 + k, (x, z), (x + size.0, z + size.1)));
        }
        let boxes: Vec<_> = walls.iter().map(|w| w.aabb()).collect();
        let world = StaticWorld::build(&floor(), &walls);
        let inside = |p: Vec3| boxes.iter().any(|b| p.x > b.min.x && p.x < b.max.x && p.z > b.min.z && p.z < b.max.z);
        let mut list = Vec::new();
        while list.len() < 12 {
            let (x, z) = (rng.unit() * 14.0 - 7.0, rng.unit() * 14.0 - 7.0);
            let free = |p: &(f32, f32)| {
                let v = Vec3::new(p.0, 0.0, p.1);
                [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z, Vec3::ZERO].iter().all(|d| !inside(v + *d * 0.45))
            };
            if free(&(x, z)) {
                list.push((x, z));
            }
        }
        let names: Vec<String> = (0..list.len()).map(|i| format!("p{i}")).collect();
        let pts: Vec<_> = names.iter().zip(&list).map(|(n, p)| (n.as_str(), p.0, p.1)).collect();
        // Links are drawn blindly, so many of them run through walls.
        let links: Vec<_> = (0..12).map(|i| (names[i].as_str(), names[(i + 1 + i % 3) % 12].as_str())).collect();
        let files = [npc("p0", ""), npc("p1", ""), npc("p2", ""), npc("p3", "")];
        let (mut n, mut b) =
            npcs(&points(&pts, &links), &[("a", &files[0]), ("b", &files[1]), ("c", &files[2]), ("d", &files[3])]);
        let mut view = input();
        for t in 0..2500u32 {
            if t % 200 == 0 {
                for i in 0..4 {
                    match (rng.unit() * 4.0) as u32 {
                        0 => n.follow(i, Target::Player),
                        1 => n.flee(i, Target::Player),
                        _ => n.go_to(i, (rng.unit() * 12.0) as u8),
                    }
                }
                view.player = Vec3::new(rng.unit() * 14.0 - 7.0, 0.0, rng.unit() * 14.0 - 7.0);
                // Half of the time everyone runs at 10 Hz.
                view.view.x = if t % 400 == 0 { 0.0 } else { 300.0 };
            }
            let before: [Vec3; 4] = std::array::from_fn(|i| n.position(i));
            step(&mut n, &mut b, &world, &view);
            for (i, from) in before.iter().enumerate() {
                let to = n.position(i);
                // Sample the move finely: a wall is 0.2 m thick.
                let parts = (from.distance(to) / 0.05).ceil().max(1.0) as u32;
                crossed += (1..=parts).filter(|k| inside(from.lerp(to, *k as f32 / parts as f32))).count();
            }
        }
    }
    assert_eq!(crossed, 0);
}

#[test]
fn two_meet_in_a_corridor() {
    let p = points(&[("a", -6.0, 0.0), ("b", 6.0, 0.0)], &[("a", "b")]);
    for (half, wide) in [(1.1, true), (0.45, false)] {
        let walls = [wall(1, (-7.0, -half - 0.2), (7.0, -half)), wall(2, (-7.0, half), (7.0, half + 0.2))];
        let world = StaticWorld::build(&floor(), &walls);
        let west = npc("a", &route("Once", &["b"]));
        let east = npc("b", &route("Once", &["a"]));
        let (mut n, mut b) = npcs(&p, &[("e", &east), ("w", &west)]);
        let mut closest = f32::MAX;
        let mut done = 0;
        for _ in 0..1500 {
            step(&mut n, &mut b, &world, &input());
            closest = closest.min(n.position(0).distance(n.position(1)));
            done += n.events.drain().filter(|e| matches!(e, NpcEvent::Arrived { .. })).count();
        }
        assert_eq!(done, 2, "half width {half}: {} {}", n.position(0), n.position(1));
        // Narrow: after a pause they pass through each other.
        assert_eq!(closest > 0.65, wide, "{closest}");
    }
}

#[test]
fn walks_round_a_standing_player_on_either_side() {
    let p = points(&[("a", 0.0, 0.0), ("b", 0.0, -12.0)], &[("a", "b")]);
    let world = StaticWorld::build(&floor(), &[]);
    for x in [-0.6, -0.1, 0.0, 0.1, 0.6] {
        let (mut n, mut b) = npcs(&p, &[("g", &npc("a", ""))]);
        n.go_to(0, 1);
        let player = Vec3::new(x, 0.0, -6.0);
        let mut closest = f32::MAX;
        let mut events = Vec::new();
        for _ in 0..900 {
            step(&mut n, &mut b, &world, &NpcInput { player, ..input() });
            closest = closest.min(n.position(0).distance(player));
            events.extend(n.events.drain());
        }
        assert_eq!(events, [NpcEvent::Arrived { npc: 0, point: 1 }], "player at x {x}");
        assert!(closest > 0.68, "{x}: {closest}");
    }
}

#[test]
fn a_blocked_link_is_replanned() {
    let p = points(
        &[("a", 0.0, 0.0), ("b", 8.0, 0.0), ("c", 0.0, 4.0), ("d", 8.0, 4.0)],
        &[("a", "b"), ("a", "c"), ("c", "d"), ("d", "b")],
    );
    let world = StaticWorld::build(&floor(), &[]);
    let door = [wall(1, (3.9, -3.0), (4.1, 2.0))];
    let shut = |b: &mut Bodies, c: &Collider| {
        let shape = Shape::cuboid((c.aabb().max - c.aabb().min) * 0.5).unwrap();
        b.spawn(&BodyDesc::fixed(shape, c.pose())).unwrap();
    };
    let (mut n, mut b) = npcs(&p, &[("g", &npc("a", ""))]);
    shut(&mut b, &door[0]);
    n.go_to(0, 1);
    let events = run(&mut n, &mut b, &world, &input(), 1500);
    assert!(events.iter().any(|e| e.1 == NpcEvent::Stuck { npc: 0 }));
    assert_eq!(arrivals(&events, 0).len(), 1, "{}", n.position(0));

    // A link the game closes is avoided without ever touching the door.
    let (mut n, mut b) = npcs(&p, &[("g", &npc("a", ""))]);
    shut(&mut b, &door[0]);
    n.block_link(0, 1, true);
    n.go_to(0, 1);
    let events = run(&mut n, &mut b, &world, &input(), 900);
    assert!(!events.iter().any(|e| e.1 == NpcEvent::Stuck { npc: 0 }));
    assert_eq!(arrivals(&events, 0).len(), 1);

    // No way at all.
    let (mut n, mut bodies) = npcs(&p, &[("g", &npc("a", ""))]);
    for (a, b) in [(0, 1), (0, 2)] {
        n.block_link(a, b, true);
    }
    let all = [wall(1, (3.9, -30.0), (4.1, 30.0))];
    shut(&mut bodies, &all[0]);
    n.go_to(0, 1);
    let events = run(&mut n, &mut bodies, &world, &input(), 400);
    assert!(events.iter().any(|e| e.1 == NpcEvent::Unreachable { npc: 0, point: 1 }));
    assert!(n.position(0).x < 4.0);
}

fn story() -> Story {
    let data = r#"(actors: [(id: "g", name: "n")], points: ["b"], events: ["go", "g_arrived", "done"],
        animations: ["study"],
        triggers: [(id: "t", on: Event("go"), do: [StartSequence("s")]),
                   (id: "u", on: Event("talk"), do: [StartDialogue("d")])],
        dialogues: [(id: "d", nodes: [(id: "x", speaker: "g", line: "hi")])],
        sequences: [(id: "s", tracks: [[Move("g", "b", 0.0), WaitEvent("g_arrived"), Anim("g", "study"),
                                        Do([Emit("done")])]])])"#
        .replace(r#""done"],"#, r#""done", "talk"],"#);
    Story::from_sources(&[("s.ron", &data), ("lang/en.ron", r#"{"n": "Guard", "hi": "Papers, please."}"#)]).unwrap()
}

/// One game step: NPCs, then the story, and events both ways.
fn tick(n: &mut Npcs, b: &mut Bodies, world: &StaticWorld, s: &mut Story) -> bool {
    step(n, b, world, &input());
    n.report(s);
    s.step(&Input::default());
    let done = s.id(Space::Event, "done").unwrap();
    let mut finished = false;
    for e in s.events.drain() {
        finished |= e == crate::story::StoryEvent::Game(done);
        n.handle(&e);
    }
    finished
}

#[test]
fn a_story_sequence_waits_for_arrival() {
    let p = points(&[("a", 0.0, 0.0), ("b", 0.0, -5.0)], &[("a", "b")]);
    let world = StaticWorld::build(&floor(), &[]);
    let (mut n, mut b) = npcs(&p, &[("g", &npc("a", ""))]);
    let mut s = story();
    n.bind(&s).unwrap();
    let go = s.id(Space::Event, "go").unwrap();
    s.raise(go);
    let done = (0..600).find(|_| tick(&mut n, &mut b, &world, &mut s)).expect("sequence finished");
    assert!(done > 200, "waited for the walk: {done}");
    assert!(n.position(0).distance(Vec3::new(0.0, 0.0, -5.0)) < 0.05);
    assert_eq!(n.action_name(0, n.anim(0).action), "idle");
    step(&mut n, &mut b, &world, &input());
    assert!(matches!(n.state(0), State::React { .. }), "{:?}", n.state(0));
    assert_eq!(n.action_name(0, n.anim(0).action), "study");
}

#[test]
fn talk_interrupts_and_resumes_the_route() {
    let p = points(&[("a", 0.0, 0.0), ("b", 0.0, -8.0)], &[("a", "b")]);
    let world = StaticWorld::build(&floor(), &[]);
    let (mut n, mut b) = npcs(&p, &[("g", &npc("a", &route("Once", &["b"])))]);
    let mut s = story();
    n.bind(&s).unwrap();
    for _ in 0..120 {
        tick(&mut n, &mut b, &world, &mut s);
    }
    let talk = s.id(Space::Event, "talk").unwrap();
    s.raise(talk);
    for _ in 0..30 {
        tick(&mut n, &mut b, &world, &mut s);
    }
    assert_eq!(n.state(0), State::Talk(Target::Player));
    assert_eq!(n.action_name(0, n.anim(0).action), "talk");
    let stopped = n.position(0);
    for _ in 0..600 {
        tick(&mut n, &mut b, &world, &mut s);
        if n.state(0) != State::Talk(Target::Player) {
            break;
        }
        assert_eq!(n.position(0), stopped);
    }
    assert_eq!(n.state(0), State::Route);
    for _ in 0..600 {
        tick(&mut n, &mut b, &world, &mut s);
    }
    assert!(n.position(0).distance(Vec3::new(0.0, 0.0, -8.0)) < 0.05);
}

#[test]
fn a_reaction_inside_a_talk_returns_to_the_talk() {
    let p = points(&[("a", 0.0, 0.0), ("b", 0.0, -8.0)], &[("a", "b")]);
    let world = StaticWorld::build(&floor(), &[]);
    let file = npc("a", &route("Loop", &["b", "a"]));
    let new = || npcs(&p, &[("g", &file)]);
    let talk = State::Talk(Target::Player);

    // One reaction, then two in a row; `end_talk` still leads back to the route.
    for reactions in [1, 2] {
        let (mut n, mut b) = new();
        n.talk(0, Target::Player);
        for _ in 0..reactions {
            n.react(0, "flinch");
            run(&mut n, &mut b, &world, &input(), 10);
        }
        // The next line of the dialogue does not cut the animation.
        n.talk(0, Target::Player);
        assert!(matches!(n.state(0), State::React { .. }));
        run(&mut n, &mut b, &world, &input(), 60);
        assert_eq!(n.state(0), talk, "{reactions}");
        n.end_talk(0);
        assert_eq!(n.state(0), State::Route);
    }

    // The talk ends while the reaction runs: finish it, then walk.
    let (mut n, mut b) = new();
    n.talk(0, Target::Player);
    n.react(0, "flinch");
    n.end_talk(0);
    assert!(matches!(n.state(0), State::React { .. }));
    run(&mut n, &mut b, &world, &input(), 60);
    assert_eq!(n.state(0), State::Route);

    // Saved between the two.
    let (mut n, mut b) = new();
    n.talk(0, Target::Player);
    n.react(0, "flinch");
    run(&mut n, &mut b, &world, &input(), 10);
    let text = ron::to_string(&n.save()).unwrap();
    let (mut other, mut c) = new();
    other.restore(&ron::from_str(&text).unwrap(), &world, &mut c).unwrap();
    run(&mut other, &mut c, &world, &input(), 60);
    assert_eq!(other.state(0), talk);
    other.end_talk(0);
    assert_eq!(other.state(0), State::Route);

    // A talk partner kept outside a reaction is not a state the module makes.
    let bad = text.replace("state:React(", "state:Idle,unused:(");
    assert_ne!(bad, text);
    assert!(other.restore(&ron::from_str(&bad).unwrap(), &world, &mut c).is_err());
}

fn crate_body(bodies: &mut Bodies, at: Vec3, half: f32) -> crate::core::pool::Handle<crate::physics::Body> {
    let shape = Shape::cuboid(Vec3::splat(half)).unwrap();
    bodies.spawn(&BodyDesc::dynamic(shape, 650.0, Pose::at(at)).unwrap()).unwrap()
}

#[test]
fn a_light_crate_on_the_way_is_pushed_or_passed() {
    let p = points(&[("a", 0.0, 0.0), ("b", 0.0, -10.0)], &[("a", "b")]);
    let world = StaticWorld::build(&floor(), &[]);
    // About 5 kg and 42 kg; seen and unseen.
    for (half, x, far) in [(0.1, 0.0, false), (0.2, 0.0, false), (0.2, 0.3, false), (0.2, 0.0, true)] {
        let (mut n, mut b) = npcs(&p, &[("g", &npc("a", ""))]);
        let start = Vec3::new(x, half, -5.0);
        let thing = crate_body(&mut b, start, half);
        n.go_to(0, 1);
        let mut impacts = EventQueue::new(8, WhenFull::RecycleOldest);
        let mut allocs = 0;
        let view = if far { NpcInput { view: Vec3::X * 200.0, view_dir: Vec3::X, ..input() } } else { input() };
        let mut events = Vec::new();
        for i in 0..900 {
            b.step(&world, &mut impacts);
            measure::section_begin();
            n.step(&world, &mut b, &view);
            allocs += measure::section_end();
            events.extend(n.events.drain().map(|e| (i, e)));
        }
        assert_eq!(allocs, 0, "pushing");
        // The low one is stepped on; the others cannot be passed without moving them.
        let pushed = b.get(thing).unwrap().center().distance(start);
        assert!(half < 0.15 || pushed > 0.05, "{pushed}");
        let what =
            format!("half {half}, x {x}, far {far}: npc {} crate {}", n.position(0), b.get(thing).unwrap().center());
        assert_eq!(arrivals(&events, 0).len(), 1, "{what}");
        assert!(!events.iter().any(|e| matches!(e.1, NpcEvent::Stuck { .. })), "{what}");
        assert!(n.position(0).y.abs() < 0.05, "{what}");
    }
}

#[test]
fn a_body_thrown_at_an_npc_does_not_launch_it() {
    let p = points(&[("a", 0.0, 0.0)], &[]);
    let world = StaticWorld::build(&floor(), &[]);
    let (mut n, mut b) = npcs(&p, &[("g", &npc("a", ""))]);
    run(&mut n, &mut b, &world, &input(), 10);
    // 180 kg at 12 m/s.
    let thing = crate_body(&mut b, Vec3::new(4.0, 0.6, 0.0), 0.325);
    b.set_velocity(thing, Vec3::new(-12.0, 1.0, 0.0), Vec3::ZERO);
    let (mut last, mut highest, mut fastest) = (n.position(0), 0.0f32, 0.0f32);
    for _ in 0..300 {
        step(&mut n, &mut b, &world, &input());
        highest = highest.max(n.position(0).y);
        fastest = fastest.max(n.position(0).distance(last) * 60.0);
        last = n.position(0);
    }
    // It did hit: the thing did not fly on through.
    assert!(b.get(thing).unwrap().center().x > -0.5, "{}", b.get(thing).unwrap().center());
    // Pushed aside at most as fast as the thing moved, and left on the ground.
    assert!(highest < 0.35, "{highest}");
    assert!(fastest < 13.0, "{fastest}");
    assert!(n.position(0).y.abs() < 0.05 && n.position(0).length() < 3.0, "{}", n.position(0));
}

#[test]
fn the_players_own_body_is_seen_followed_and_not_walked_into() {
    use crate::physics::{Character, CharacterConfig};
    let p = points(&[("a", 0.0, 0.0)], &[]);
    let world = StaticWorld::build(&floor(), &[]);
    let extra = r#"sight:(distance:10.0,angle:0.8), reactions:[(on:Seen,do:Follow)],"#;
    let (mut n, mut b) = npcs(&p, &[("g", &npc("a", extra))]);
    let at = Vec3::new(0.0, 0.0, -6.0);
    Character::new(CharacterConfig::default(), at, &mut b).unwrap();
    let events = run(&mut n, &mut b, &world, &NpcInput { player: at, ..input() }, 600);
    assert!(events.iter().any(|e| e.1 == NpcEvent::Saw { npc: 0 }));
    assert!(!events.iter().any(|e| matches!(e.1, NpcEvent::Stuck { .. })));
    let gap = n.position(0).distance(at);
    assert!((1.5..=2.1).contains(&gap), "{gap}");
}

#[test]
fn save_and_load_put_the_bodies_back() {
    let (mut n, mut b, world) = busy();
    run(&mut n, &mut b, &world, &input(), 250);
    let hit = |n: &Npcs| Damage {
        source: NOBODY,
        target: Bodies::object(n.body(2).unwrap()),
        amount: 99.0,
        point: Vec3::ZERO,
        direction: Vec3::X,
        impulse: 0.0,
        kind: 0,
    };
    let alive = n.save();
    let d = hit(&n);
    assert_eq!(n.damage(&d, &mut b), Outcome::Died);
    let dead = n.save();
    for (save, count) in [(&alive, 4), (&dead, 3), (&alive, 4)] {
        n.restore(save, &world, &mut b).unwrap();
        assert_eq!(b.colliders().len(), count);
        for i in 0..n.len() {
            let Some(body) = n.body(i) else { continue };
            assert_eq!(b.get(body).unwrap().pose().position(), n.position(i));
            assert_eq!(n.npc_of(Bodies::object(body)), Some(i));
        }
        // A query at its place finds it.
        let scene = Scene { world: &world, moving: b.colliders() };
        let above = n.position(0) + Vec3::Y * 3.0;
        let hit = scene.raycast(above, Vec3::NEG_Y, 4.0, Filter::from(NPC_LAYER)).unwrap();
        assert_eq!(n.npc_of(hit.object), Some(0));
    }
}

/// Four walkers, a player in the middle and a shot: enough to touch most of the code.
fn busy() -> (Npcs, Bodies, StaticWorld) {
    let p = points(
        &[("a", -6.0, -6.0), ("b", 6.0, -6.0), ("c", 6.0, 6.0), ("d", -6.0, 6.0)],
        &[("a", "b"), ("b", "c"), ("c", "d"), ("d", "a")],
    );
    let extra = r#"look:(distance:6.0,angle:2.0), sight:(distance:12.0,angle:1.0), health:50.0,
        attack:(range:1.5,every:1.0), reactions:[(on:Noise("shot"),do:Flee),(on:Hurt,do:React("flinch"))],"#;
    let files: Vec<String> = [("a", "c"), ("b", "d"), ("c", "a"), ("d", "b")]
        .iter()
        .map(|(from, to)| npc(from, &format!("{extra}{}", route("Loop", &[to, from]))))
        .collect();
    let (n, b) = npcs(&p, &[("n0", &files[0]), ("n1", &files[1]), ("n2", &files[2]), ("n3", &files[3])]);
    (n, b, StaticWorld::build(&floor(), &[wall(1, (-2.0, -0.1), (2.0, 0.1))]))
}

fn positions(n: &Npcs) -> Vec<[u32; 4]> {
    (0..n.len())
        .map(|i| {
            let p = n.position(i);
            [p.x.to_bits(), p.y.to_bits(), p.z.to_bits(), n.anim(i).yaw.to_bits()]
        })
        .collect()
}

#[test]
fn deterministic_and_no_allocation_per_step() {
    let play = || {
        let (mut n, mut b, world) = busy();
        let mut impacts = EventQueue::new(8, WhenFull::RecycleOldest);
        let view = NpcInput { player: Vec3::new(1.0, 0.0, 2.0), ..input() };
        let mut allocs = 0;
        for step in 0..1500 {
            measure::section_begin();
            if step == 700 {
                n.noise(0, Vec3::ZERO, 20.0);
            }
            b.step(&world, &mut impacts);
            n.step(&world, &mut b, &view);
            allocs += measure::section_end();
            n.events.drain().for_each(drop);
        }
        (positions(&n), allocs)
    };
    let (a, allocs) = play();
    assert_eq!(allocs, 0);
    assert_eq!(a, play().0);
}

#[test]
fn save_and_load_in_the_middle_of_a_route() {
    let (mut n, mut b, world) = busy();
    run(&mut n, &mut b, &world, &input(), 250);
    let hit = Damage {
        source: NOBODY,
        target: Bodies::object(n.body(1).unwrap()),
        amount: 20.0,
        point: Vec3::ZERO,
        direction: Vec3::X,
        impulse: 0.0,
        kind: 0,
    };
    assert_eq!(n.damage(&hit, &mut b), Outcome::Hurt);
    let text = ron::to_string(&n.save()).unwrap();
    let (mut other, mut c, _) = busy();
    other.restore(&ron::from_str(&text).unwrap(), &world, &mut c).unwrap();
    assert_eq!(other.health(1).unwrap().current(), 30.0);
    assert_eq!(other.state(1), n.state(1));
    run(&mut n, &mut b, &world, &input(), 600);
    run(&mut other, &mut c, &world, &input(), 600);
    for i in 0..4 {
        assert!(n.position(i).distance(other.position(i)) < 0.02, "{i}: {} {}", n.position(i), other.position(i));
        assert_eq!(n.state(i), other.state(i));
    }
}

#[test]
fn reactions_sight_damage_death_attack_and_follow() {
    let p = points(&[("a", 0.0, 0.0), ("b", 0.0, 12.0), ("c", -12.0, 0.0)], &[("a", "b"), ("a", "c")]);
    let world = StaticWorld::build(&floor(), &[]);
    let file = npc(
        "a",
        r#"look:(distance:8.0,angle:1.5), sight:(distance:10.0,angle:0.8), health:30.0,
           attack:(range:1.5,every:1.0), reactions:[(on:Seen,do:Attack),(on:Noise("shot"),do:Flee)],"#,
    );
    let (mut n, mut b) = npcs(&p, &[("g", &file)]);
    // Behind it: not seen.
    let behind = NpcInput { player: Vec3::new(0.0, 0.0, 5.0), ..input() };
    assert!(run(&mut n, &mut b, &world, &behind, 60).is_empty());
    let ahead = NpcInput { player: Vec3::new(0.0, 0.0, -5.0), ..input() };
    let mut pressed = 0;
    for _ in 0..600 {
        step(&mut n, &mut b, &world, &ahead);
        pressed += u32::from(n.anim(0).attack);
    }
    assert_eq!(n.state(0), State::Attack(Target::Player));
    assert!((5..=10).contains(&pressed), "{pressed}");
    assert!(n.position(0).distance(ahead.player) < 1.6);
    assert!(n.anim(0).look.unwrap().z < -0.5, "looks ahead and up");

    n.noise(0, Vec3::new(0.0, 0.0, -5.0), 20.0);
    run(&mut n, &mut b, &world, &ahead, 900);
    assert!(n.position(0).distance(ahead.player) > 10.0, "{}", n.position(0));

    let mut hit = Damage {
        source: NOBODY,
        target: Bodies::object(n.body(0).unwrap()),
        amount: 30.0,
        point: Vec3::ZERO,
        direction: Vec3::X,
        impulse: 0.0,
        kind: 0,
    };
    assert_eq!(n.damage(&hit, &mut b), Outcome::Died);
    assert_eq!(n.state(0), State::Disabled);
    // Gone from queries and contacts.
    assert_eq!(n.body(0), None);
    assert!(b.colliders().is_empty());
    hit.target = ObjectId::Moving(5);
    assert_eq!(n.damage(&hit, &mut b), Outcome::Ignored);

    let (mut n, mut b) = npcs(&p, &[("g", &npc("a", ""))]);
    n.follow(0, Target::Player);
    let player = NpcInput { player: Vec3::new(6.0, 0.0, 0.0), ..input() };
    run(&mut n, &mut b, &world, &player, 600);
    assert!((1.5..=2.1).contains(&n.position(0).distance(player.player)), "{}", n.position(0));
}

#[test]
fn turns_on_the_spot_and_matches_foot_speed() {
    let p = points(&[("a", 0.0, 0.0), ("b", 0.0, 9.0)], &[("a", "b")]);
    let world = StaticWorld::build(&floor(), &[]);
    let (mut n, mut b) = npcs(&p, &[("g", &npc("a", "walk_clip_speed:0.7,"))]);
    n.go_to(0, 1);
    run(&mut n, &mut b, &world, &input(), 5);
    assert_eq!(n.action_name(0, n.anim(0).action), "turn");
    assert!(n.position(0).length() < 0.01);
    run(&mut n, &mut b, &world, &input(), 120);
    assert_eq!(n.action_name(0, n.anim(0).action), "walk");
    assert!((n.anim(0).rate - 2.0).abs() < 0.05, "{}", n.anim(0).rate);
}

fn codes(errors: Errors) -> Vec<&'static str> {
    errors.iter().map(|e| e.info.code).collect()
}

fn parse_errors(points: &str, files: &[(&str, &str)]) -> Errors {
    NpcSet::parse(points, files, &NAMES, &[]).err().expect("must fail")
}

#[test]
fn every_error_code() {
    let good = points(&[("gate", 0.0, 0.0), ("yard", 5.0, 0.0)], &[]);
    let missing = NpcSet::load_dir("/no/such/npcs", &NAMES, &[]).err().unwrap();
    assert_eq!(codes(missing), ["E1050"]);
    assert_eq!(codes(parse_errors("(points: 3)", &[])), ["E1051"]);
    assert_eq!(codes(parse_errors(&good, &[("g", "(")])), ["E1051"]);

    // All problems in one run, each with the closest name.
    let bad = r#"(character:"gaurd", start:"gat", walk_speed:-1.0, actions:(idle:"idel"),
        route:(stops:[(point:"yrd")]), reactions:[(on:Noise("shoot"),do:Attack),(on:Seen,do:Flee)])"#;
    let errors = parse_errors(&good, &[("g", bad)]);
    let all: String = errors.iter().map(|e| e.to_string()).collect();
    for hint in [
        "did you mean `guard`",
        "did you mean `gate`",
        "did you mean `idle`",
        "did you mean `yard`",
        "did you mean `shot`",
    ] {
        assert!(all.contains(hint), "{hint}: {all}");
    }
    assert_eq!(codes(errors).iter().filter(|c| **c == "E1053").count(), 3, "{all}");

    let file = npc("gate", "");
    let many: Vec<String> = (0..17).map(|i| format!("n{i}")).collect();
    let many: Vec<(&str, &str)> = many.iter().map(|n| (n.as_str(), file.as_str())).collect();
    assert_eq!(codes(parse_errors(&good, &many)), ["E1054"]);

    let world = StaticWorld::build(&floor(), &[wall(1, (2.0, -5.0), (3.0, 5.0)), wall(2, (-0.5, -0.5), (0.5, 0.5))]);
    let (mut n, _) = npcs(&good, &[("g", &npc("gate", &route("Once", &["yard"])))]);
    let found = codes(n.check(Scene { world: &world, moving: &[] }).unwrap_err());
    assert!(found.contains(&"E1055") && found.contains(&"E1057"), "{found:?}");

    let mut save = n.save();
    let other = points(&[("gate", 0.0, 0.0)], &[]);
    let (mut small, mut sb) = npcs(&other, &[("g", &npc("gate", ""))]);
    let e = small.restore(&save, &world, &mut sb).unwrap_err();
    assert_eq!(e.info.code, "E1056");
    save = small.save();
    assert!(small.restore(&save, &world, &mut sb).is_ok());

    let s = Story::from_sources(&[("s.ron", r#"(points: ["yrad"])"#), ("lang/en.ron", "{}")]).unwrap();
    let errors = n.bind(&s).unwrap_err();
    assert!(errors[0].to_string().contains("did you mean `yard`"));
    assert_eq!(codes(errors), ["E1052"]);

    assert_eq!(crate::core::error::NPC_STUCK.code, "E1060");
}
