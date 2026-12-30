use glam::Vec2;

use super::*;
use crate::combat::Falloff;
use crate::core::measure;
use crate::core::names::Names;
use crate::fracture::{self, Definition, Record};
use crate::physics::{BodiesConfig, BodiesSave, Character, CharacterConfig, CharacterInput, Triangle};

const NAMES: Names =
    Names { kinds: &["bullet", "blast"], effects: &["fireball"], sounds: &["boom"], events: &["alarm"], ..Names::NONE };

fn file(fields: &str, triggers: &str) -> String {
    format!(
        "(damage: 100, kind: \"blast\", impulse: 200, effect: \"fireball\", sound: \"boom\", {fields}, \
         flash: (color: (1, 0.6, 0.3), intensity: 40, seconds: 0.2), shake: (strength: 0.5, seconds: 0.6), \
         triggers: [{triggers}])"
    )
}

/// 0 barrel (damage, event), 1 grenade (fuse), 2 shell (impact).
fn set() -> ExplosiveSet {
    let barrel = file("inner: 0.5, outer: 4", "Damage, Event(\"alarm\")");
    let grenade = file("inner: 1, outer: 5, falloff: Squared", "Fuse(1.5)");
    let shell = file("inner: 1, outer: 5", "Impact(3)");
    ExplosiveSet::parse(&[("shell", "s", &shell), ("barrel", "b", &barrel), ("grenade", "g", &grenade)], &NAMES)
        .unwrap()
}

fn quad(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> [Triangle; 2] {
    [Triangle::new(a, b, c), Triangle::new(a, c, d)]
}

/// A floor, and a wall at x = 1 from z = -3 to `end`, `height` tall.
fn ground(end: f32, height: f32) -> StaticWorld {
    let f = |x: f32, z: f32| Vec3::new(x, 0.0, z);
    let mut t = quad(f(-30.0, -30.0), f(-30.0, 30.0), f(30.0, 30.0), f(30.0, -30.0)).to_vec();
    let up = Vec3::Y * height;
    t.extend(quad(f(1.0, -3.0), f(1.0, end), f(1.0, end) + up, f(1.0, -3.0) + up));
    StaticWorld::build(&t, &[])
}

struct Sim {
    world: StaticWorld,
    bodies: Bodies,
    fractures: Fractures,
    explosives: Explosives,
    impacts: EventQueue<Impact>,
    damage: EventQueue<Damage>,
    player: ObjectId,
    /// Of the last step.
    hits: Vec<Damage>,
    push: Vec3,
}

impl Sim {
    fn new(world: StaticWorld, capacity: usize) -> Self {
        Self {
            world,
            bodies: Bodies::new(BodiesConfig { bodies: 512, contacts: 4096, ..Default::default() }),
            fractures: Fractures::new(64),
            explosives: Explosives::new(set(), capacity),
            impacts: EventQueue::new(256, WhenFull::RecycleOldest),
            damage: EventQueue::new(2048, WhenFull::Reject),
            player: NOBODY,
            hits: Vec::with_capacity(2048),
            push: Vec3::ZERO,
        }
    }
    fn step(&mut self) {
        self.bodies.step(&self.world, &mut self.impacts);
        for hit in self.impacts.drain() {
            self.explosives.impact(&self.bodies, &hit);
            self.fractures.impact(&mut self.bodies, &hit, 0.3);
        }
        self.blast();
        for hit in self.damage.drain() {
            self.fractures.damage(&mut self.bodies, &hit, 0.3);
            self.explosives.damage(&self.bodies, &hit);
            self.hits.push(hit);
        }
        self.fractures.step(&mut self.bodies);
    }
    /// Only the explosives.
    fn blast(&mut self) {
        self.hits.clear();
        self.push = self.explosives.step(BlastScene {
            world: &self.world,
            bodies: &mut self.bodies,
            fractures: &mut self.fractures,
            damage: &mut self.damage,
            player: self.player,
        });
    }
    fn cube(&mut self, at: Vec3, half: f32) -> Handle<Body> {
        let d = BodyDesc::dynamic(Shape::cuboid(Vec3::splat(half)).unwrap(), 500.0, Pose::at(at)).unwrap();
        self.bodies.spawn(&d).unwrap()
    }
    fn barrel(&mut self, at: Vec3) -> Handle<Charge> {
        let h = self.cube(at, 0.25);
        self.explosives.place(0, &self.bodies, h).unwrap()
    }
    /// A blast of `kind` at `at` now.
    fn boom(&mut self, kind: u16, at: Vec3) {
        let h = self.explosives.hold(kind, NOBODY, at).unwrap();
        self.explosives.detonate(h);
        self.blast();
    }
    fn hit(&mut self, body: Handle<Body>) -> Option<Damage> {
        self.hits.extend(self.damage.drain());
        self.hits.iter().copied().find(|d| d.target == Bodies::object(body))
    }
    /// A standing wall of 4 x 2 pieces of 0.5 m, 0.2 m thick, its middle at `at`. Anchored at the bottom.
    fn wall(&mut self, at: Vec3, material: Material) -> Handle<Body> {
        let half = Vec3::new(1.0, 0.5, 0.1);
        let h = self.bodies.spawn(&BodyDesc::fixed(Shape::cuboid(half).unwrap(), Pose::at(at))).unwrap();
        let centers: Vec<Vec3> =
            (0..8).map(|i| Vec3::new((i % 4) as f32 * 0.5 - 0.75, (i / 4) as f32 * 0.5 - 0.25, 0.0)).collect();
        let near = |a: Vec3, b: Vec3| (a.distance(b) - 0.5).abs() < 0.01;
        let hulls: Vec<[Vec3; 8]> = centers.iter().map(|c| corners(*c, Vec3::new(0.25, 0.25, 0.1))).collect();
        let pieces: Vec<Record> = (0..8)
            .map(|i| Record {
                mesh: i as u32,
                hull: &hulls[i],
                center: centers[i],
                radius: 0.37,
                mass: 40.0,
                neighbours: (0..8).filter(|j| near(centers[i], centers[*j])).map(|j| 1 << j).sum(),
            })
            .collect();
        let d = Definition { mesh: 9, material, threshold: None, anchors: 0b1111, break_event: None, pieces: &pieces };
        self.fractures.add(&self.bodies, h, d).unwrap();
        h
    }
}

fn corners(c: Vec3, half: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|j| {
        c + half * Vec3::new((j & 1) as f32 * 2.0 - 1.0, (j >> 1 & 1) as f32 * 2.0 - 1.0, (j >> 2) as f32 * 2.0 - 1.0)
    })
}

#[test]
fn falloff_values() {
    let set = set();
    let [barrel, grenade, _] = set.all() else { panic!() };
    assert_eq!((barrel.falloff, grenade.falloff), (Falloff::Linear, Falloff::Squared));
    for (d, linear, squared) in [(0.0, 1.0, 1.0), (0.5, 1.0, 1.0), (4.0, 0.0, 0.0625), (5.0, 0.0, 0.0)] {
        assert_eq!((barrel.falloff_at(d), grenade.falloff_at(d)), (linear, squared), "{d}");
    }
    assert_eq!(barrel.falloff_at(2.25), 0.5);
    assert_eq!(grenade.falloff_at(3.0), 0.25);

    // The distance counts to the surface: 2.25 m to a cube with its middle at 2.5 m.
    let mut s = Sim::new(StaticWorld::default(), 4);
    let (near, far) = (s.cube(Vec3::X * 2.5, 0.25), s.cube(Vec3::NEG_X * 4.3, 0.25));
    s.boom(0, Vec3::ZERO);
    let hit = s.hit(near).unwrap();
    assert!((hit.amount - 50.0).abs() < 0.01 && hit.direction == Vec3::X && hit.kind == 1, "{hit:?}");
    let v = s.bodies.get(near).unwrap();
    assert!((v.velocity().x - 100.0 / v.mass()).abs() < 0.01 && v.spin().length() > 0.1, "{v:?}");
    assert_eq!(s.hit(far), None);
}

#[test]
fn bad_data_reports_everything_at_once() {
    let bad = file("inner: 6, outer: 5", "Impact(0.1), Damage, Damage, Event(\"alram\")").replace("boom", "bom");
    let empty = file("inner: 1, outer: NaN", "").replace("(1, 0.6", "(2, 0.6");
    let files = [("a", "a.ron", bad.as_str()), ("b", "b.ron", "(inner: 1"), ("c", "c.ron", empty.as_str())];
    let errors = ExplosiveSet::parse(&files, &NAMES).unwrap_err();
    let seen: Vec<_> = errors.iter().map(|e| (e.info.code, e.subject.as_str(), e.limit.as_str())).collect();
    for (code, subject, limit) in [
        ("E0563", "a.ron inner", "0 to 5"),
        ("E0562", "a.ron sound", "boom"),
        ("E0563", "a.ron triggers.Impact", "0.5 to 1000"),
        ("E0563", "a.ron triggers", "each trigger once"),
        ("E0562", "a.ron triggers.Event", "alarm"),
        ("E0561", "b.ron", "explosive RON"),
        ("E0563", "c.ron outer", "0.1 to 100"),
        ("E0563", "c.ron flash.color", "0 to 1"),
        ("E0563", "c.ron triggers", "at least one of Fuse, Impact, Damage, Event"),
    ] {
        assert!(seen.contains(&(code, subject, limit)), "{code} {subject}: {seen:?}");
    }
    assert_eq!(ExplosiveSet::load_dir("no/such/folder", &NAMES).unwrap_err()[0].info.code, "E0560");
}

#[test]
fn a_wall_protects_what_it_hides() {
    let at = Vec3::new(2.0, 0.5, 0.0);
    let amount = |end, height| {
        let mut s = Sim::new(ground(end, height), 4);
        let h = s.cube(at, 0.4);
        s.boom(0, Vec3::new(0.0, 0.5, 0.0));
        (s.hit(h).map_or(0.0, |d| d.amount), s.bodies.get(h).unwrap().velocity().length())
    };
    let open = amount(-2.0, 2.0);
    assert!(open.0 > 50.0 && open.1 > 0.5, "{open:?}");
    assert_eq!(amount(3.0, 2.0), (0.0, 0.0));
    // The middle is hidden, one side or the top is not.
    for (end, height) in [(0.1, 2.0), (3.0, 0.6)] {
        let part = amount(end, height);
        assert!(part.0 > 0.0 && part.0 < open.0 && part.1 > 0.0, "{part:?} of {open:?}");
    }
}

#[test]
fn large_bodies_shield_but_glass_and_small_ones_do_not() {
    let behind = Vec3::new(0.0, 0.5, 2.0);
    let mut s = Sim::new(StaticWorld::default(), 4);
    let (h, _) = (s.cube(behind, 0.2), s.cube(Vec3::new(0.0, 0.5, 1.0), 0.3));
    s.boom(0, Vec3::Y * 0.5);
    assert!(s.hit(h).is_some());
    for (material, hidden) in [(Material::Brick, true), (Material::Glass, false)] {
        let mut s = Sim::new(StaticWorld::default(), 8);
        let h = s.cube(behind, 0.2);
        s.wall(Vec3::new(0.0, 0.5, 1.0), material);
        // The second blast of the same step still meets the wall the first one broke.
        for _ in 0..2 {
            let c = s.explosives.hold(0, NOBODY, Vec3::Y * 0.5).unwrap();
            s.explosives.detonate(c);
        }
        s.blast();
        assert_ne!(s.fractures.detached(0), 0);
        assert_eq!(s.hit(h).is_none(), hidden, "{material:?}");
    }
}

#[test]
fn zero_distance_is_defined() {
    let mut s = Sim::new(StaticWorld::default(), 4);
    let at = Vec3::new(3.0, 1.0, -2.0);
    let h = s.cube(at, 0.25);
    s.wall(at, Material::Ceramic);
    s.boom(0, at);
    let hit = s.hit(h).unwrap();
    assert_eq!((hit.amount, hit.direction), (100.0, Vec3::Y));
    let b = s.bodies.get(h).unwrap();
    assert!(b.velocity().is_finite() && b.spin().is_finite() && b.velocity().y > 1.0);
    for _ in 0..30 {
        s.step();
    }
    assert!(s.bodies.iter().all(|(_, b)| b.pose().position().is_finite() && b.velocity().is_finite()));
}

#[test]
fn a_chain_runs_outwards_with_a_cap_per_step() {
    let mut s = Sim::new(StaticWorld::default(), 20);
    // Each reaches the next two.
    let line: Vec<_> = (0..20).map(|i| s.barrel(Vec3::X * (i as f32 * 1.9))).collect();
    let killer = ObjectId::Moving(400);
    let first = s.explosives.get(line[0]).unwrap().body.unwrap();
    let shot = Damage {
        source: killer,
        target: Bodies::object(first),
        amount: 1.0,
        point: Vec3::ZERO,
        direction: Vec3::X,
        impulse: 0.0,
        kind: 0,
    };
    s.explosives.damage(&s.bodies, &shot);
    s.explosives.damage(&s.bodies, &shot);
    let mut seen = Vec::new();
    for (blasts, left) in [(8, 12), (8, 4), (4, 0), (0, 0)] {
        s.blast();
        assert_eq!((s.explosives.blasts().len(), s.explosives.iter().count()), (blasts, left));
        seen.extend(s.explosives.blasts().iter().map(|b| (b.position.x / 1.9).round() as i32));
        assert!(s.explosives.blasts().iter().all(|b| b.source == killer));
    }
    assert_eq!(seen, (0..20).collect::<Vec<_>>());
    assert_eq!((s.bodies.iter().count(), s.explosives.stats()), (0, ExplosivesStats::default()));
}

#[test]
fn a_full_pool_refuses() {
    let mut s = Sim::new(StaticWorld::default(), 2);
    let held = s.explosives.hold(1, NOBODY, Vec3::ZERO).unwrap();
    let barrel = s.barrel(Vec3::X * 20.0);
    let body = s.cube(Vec3::X * 25.0, 0.25);
    assert!(s.explosives.hold(1, NOBODY, Vec3::ZERO).is_none());
    assert!(s.explosives.place(0, &s.bodies, body).is_none());
    assert_eq!(s.explosives.stats().rejected, 2);
    assert!(s.explosives.get(held).is_some() && s.explosives.get(barrel).is_some());
    s.explosives.remove(held, &mut s.bodies);
    assert!(s.explosives.hold(9, NOBODY, Vec3::ZERO).is_none(), "unknown kind");
    let owned = s.explosives.get(barrel).unwrap().body.unwrap();
    assert!(s.explosives.place(0, &s.bodies, owned).is_none(), "one charge per body");
    assert!(s.explosives.place(0, &s.bodies, body).is_some());
    // Someone else takes the body: counted, and no blast.
    s.explosives.detonate(barrel);
    s.bodies.despawn(owned);
    s.blast();
    assert_eq!((s.explosives.blasts().len(), s.explosives.stats().orphaned), (0, 1));
    // A full body pool leaves the charge in the hand.
    let held = s.explosives.hold(1, NOBODY, Vec3::ZERO).unwrap();
    let ball = BodyDesc::dynamic(Shape::sphere(0.05).unwrap(), 2000.0, Pose::at(Vec3::Y)).unwrap();
    while s.bodies.spawn(&ball).is_some() {}
    assert!(!s.explosives.throw(held, &mut s.bodies, &ball));
    assert_eq!((s.explosives.get(held).unwrap().body, s.explosives.get(held).unwrap().fuse), (None, None));
}

fn throw(s: &mut Sim, kind: u16, velocity: Vec3) -> Handle<Charge> {
    let from = Vec3::new(-3.0, 1.5, 0.0);
    let h = s.explosives.hold(kind, NOBODY, from).unwrap();
    let mut ball = BodyDesc::dynamic(Shape::sphere(0.05).unwrap(), 2000.0, Pose::at(from)).unwrap();
    ball.velocity = velocity;
    assert!(s.explosives.throw(h, &mut s.bodies, &ball));
    h
}

#[test]
fn triggers_set_it_off() {
    // Fuse: 1.5 s after the throw, after it hit the wall and the floor.
    let mut s = Sim::new(ground(3.0, 3.0), 4);
    throw(&mut s, 1, Vec3::new(8.0, 1.0, 0.0));
    let step = (1..200).find(|_| {
        s.step();
        !s.explosives.blasts().is_empty()
    });
    assert_eq!(step, Some(90));
    let at = s.explosives.blasts()[0].position;
    assert!(at.x < 1.0 && at.y < 0.5, "{at}");

    // A lit one goes off in the hand, where the hand is.
    let h = s.explosives.hold(1, NOBODY, Vec3::ZERO).unwrap();
    s.explosives.arm(h);
    for i in 1..=90 {
        s.explosives.carry(h, Vec3::X * i as f32);
        assert!(s.explosives.blasts().is_empty() || i == 1);
        s.step();
    }
    assert_eq!(s.explosives.blasts()[0].position, Vec3::X * 90.0);

    // Impact: at the wall. A soft landing does nothing.
    throw(&mut s, 2, Vec3::new(12.0, 0.0, 0.0));
    let soft = s.cube(Vec3::new(-6.0, 0.26, 0.0), 0.25);
    let soft = s.explosives.place(2, &s.bodies, soft).unwrap();
    let step = (1..60).find(|_| {
        s.step();
        !s.explosives.blasts().is_empty()
    });
    assert!(step.is_some_and(|n| n < 25) && s.explosives.blasts()[0].position.x > 0.7);
    assert!(s.explosives.get(soft).is_some());

    // A story event reaches the kinds that wait for it, and only those.
    let barrel = s.barrel(Vec3::new(-20.0, 0.25, 0.0));
    s.explosives.event(1);
    s.step();
    assert!(s.explosives.get(barrel).is_some());
    s.explosives.event(0);
    s.step();
    assert!(s.explosives.get(barrel).is_none() && s.explosives.get(soft).is_some());
}

#[test]
fn breakable_objects_break_outwards_and_the_rest_stands() {
    let mut s = Sim::new(StaticWorld::default(), 4);
    let center = Vec3::new(-1.6, 0.5, 0.4);
    s.wall(Vec3::Y * 0.5, Material::Brick);
    let weak = file("inner: 0.5, outer: 1.2", "Damage").replace("200", "60");
    s.explosives.set = ExplosiveSet::parse(&[("weak", "w", &weak)], &NAMES).unwrap();
    s.boom(0, center);
    let gone = s.fractures.detached(0);
    // The left column only: pieces 0 and 4.
    assert_eq!(gone, 0b1_0001, "{gone:b}");
    s.fractures.step(&mut s.bodies);
    let mut flying = 0;
    for (_, b) in s.bodies.iter().filter(|(_, b)| b.motion() == Motion::Dynamic) {
        let out = (b.center() - center).normalize();
        assert!(b.velocity().normalize().dot(out) > 0.99, "{:?}", b.velocity());
        assert!(b.velocity().length() <= BLAST_SPEED);
        flying += 1;
    }
    assert_eq!(flying, 2);
    // Too weak for the rest, however many standing pieces it touches.
    s.boom(0, center);
    assert_eq!(s.fractures.detached(0), gone);
}

#[test]
fn the_player_is_pushed_into_the_air() {
    let mut s = Sim::new(ground(-3.0, 1.0), 4);
    let mut player = Character::new(CharacterConfig::default(), Vec3::new(2.0, 0.0, 0.0), &mut s.bodies).unwrap();
    for _ in 0..5 {
        s.step();
        player.step(&s.world, &mut s.bodies, CharacterInput::default());
    }
    s.player = Bodies::object(player.body());
    s.boom(0, Vec3::new(0.5, 0.3, 0.0));
    let hit = s.hit(player.body()).unwrap();
    assert!(hit.impulse > 0.0 && (hit.impulse - s.push.length()).abs() < 0.01, "{hit:?} {}", s.push);
    player.knock(s.push);
    player.step(&s.world, &mut s.bodies, CharacterInput { walk: Vec2::ZERO, ..Default::default() });
    assert!(player.ground().is_none() && player.velocity.x > 0.5 && player.velocity.y > 0.3, "{}", player.velocity);
    player.knock(Vec3::NAN);
    player.knock(Vec3::Y * 1e9);
    assert!(player.velocity.length() < 25.0);
}

/// Boxes, barrels, breakable walls and a grenade, all at once.
fn busy() -> Sim {
    let mut s = Sim::new(ground(3.0, 2.0), 32);
    for i in 0..40 {
        s.cube(Vec3::new((i % 8) as f32 * 0.8 - 5.0, 0.3 + (i / 8) as f32 * 0.55, 2.0), 0.25);
    }
    for i in 0..12 {
        s.barrel(Vec3::new(i as f32 * 0.52 - 5.0, 0.25, 0.0));
    }
    s.wall(Vec3::new(-3.0, 0.5, -1.0), Material::Brick);
    s.wall(Vec3::new(-0.5, 0.5, -1.5), Material::Glass);
    throw(&mut s, 1, Vec3::new(1.0, 2.0, 0.5));
    s
}

type State = (BodiesSave, fracture::FracturesSave, ExplosivesSave);

fn save(s: &Sim) -> String {
    let state: State = (s.bodies.save(), s.fractures.save_with_bodies(&s.bodies), s.explosives.save());
    serde_json::to_string(&state).unwrap()
}

#[test]
fn two_runs_are_equal_and_a_save_continues_bit_for_bit() {
    let mut s = busy();
    let mut history = Vec::new();
    let (mut lit, mut chain) = (None, None);
    for step in 0..130 {
        s.step();
        history.push(save(&s));
        if step == 60 {
            assert!(s.explosives.iter().any(|(_, c)| c.fuse.is_some_and(|left| left > 0)));
            lit = Some(step);
        }
        if s.explosives.waiting() > 0 {
            chain.get_or_insert(step);
        }
    }
    assert!(s.explosives.iter().count() == 0 && s.fractures.detached(0) != 0);
    assert_eq!(s.explosives.stats(), ExplosivesStats::default());
    assert_eq!(s.bodies.stats().dropped_contacts, 0);

    let mut again = busy();
    for state in &history {
        again.step();
        assert!(save(&again) == *state);
    }
    for from in [lit.unwrap(), chain.expect("more than one step of blasts")] {
        let mut s = busy();
        let state: State = serde_json::from_str(&history[from]).unwrap();
        s.bodies.restore(&state.0, &s.world).unwrap();
        s.fractures.adopt(&state.1, &s.bodies).unwrap();
        s.explosives.adopt(&state.2, &s.bodies).unwrap();
        for state in &history[from + 1..] {
            s.step();
            assert!(save(&s) == *state, "from {from}");
        }
    }
}

#[test]
fn a_damaged_save_changes_nothing() {
    let mut s = busy();
    s.step();
    let good = serde_json::to_value(s.explosives.save()).unwrap();
    let first = good["charges"]["items"][0].clone();
    let handle = serde_json::to_value(s.explosives.iter().next().unwrap().0).unwrap();
    type Change = Box<dyn Fn(&mut serde_json::Value)>;
    let changes: [(&str, Change); 6] = [
        ("kinds", Box::new(|v| v["kinds"][0] = "other".into())),
        ("kind", Box::new(|v| v["charges"]["items"][0]["kind"] = 7.into())),
        ("fuse", Box::new(|v| v["charges"]["items"][0]["fuse"] = 7.into())),
        ("body", Box::new(move |v| v["charges"]["items"][1]["body"] = first["body"].clone())),
        ("waiting", Box::new(move |v| v["waiting"] = vec![handle.clone(), handle.clone()].into())),
        ("charges", Box::new(|v| v["charges"]["age"] = Vec::<u32>::new().into())),
    ];
    for (what, change) in changes {
        let mut v = good.clone();
        change(&mut v);
        let e = s.explosives.adopt(&serde_json::from_value(v).unwrap(), &s.bodies).unwrap_err();
        assert_eq!((e.info.code, e.measured.as_str()), ("E1302", what));
        assert_eq!(serde_json::to_value(s.explosives.save()).unwrap(), good);
    }
}

#[test]
fn no_allocation_per_step() {
    let mut s = busy();
    let mut blasts = 0;
    for step in 0..150 {
        measure::section_begin();
        s.step();
        let allocations = measure::section_end();
        blasts += s.explosives.blasts().len();
        assert_eq!(allocations, 0, "step {step}");
    }
    assert_eq!(blasts, 13);
}
