use glam::DVec3;

use super::*;
use crate::physics::narrow::{self, Cloud, Convex};

struct Objects {
    triangles: Vec<Triangle>,
    moving: Vec<Collider>,
    world: StaticWorld,
    all: Vec<(ObjectId, Layers, Cloud)>,
}

impl Objects {
    fn random(rng: &mut Rng, triangles: usize, solids: u32, size: f32) -> Self {
        let triangles: Vec<_> = (0..triangles).map(|_| rng.triangle(size)).collect();
        let solids: Vec<_> = (0..solids).map(|i| rng.collider(i, size)).collect();
        let moving: Vec<_> = (0..6).map(|i| rng.collider(i, size)).collect();
        let world = StaticWorld::build(&triangles, &solids);
        assert_eq!(world.skipped_triangles(), 0);
        let tri = triangles
            .iter()
            .zip(0..)
            .map(|(t, i)| (ObjectId::Triangle(i), t.layers, Cloud::new(t.points.iter().map(|p| p.as_dvec3()), 0.0)));
        let solid = solids.iter().map(|c| (ObjectId::Solid(c.id), c.layers, c.shape().cloud(c.pose())));
        let body = moving.iter().map(|c| (ObjectId::Moving(c.id), c.layers, c.shape().cloud(c.pose())));
        let all = tri.chain(solid).chain(body).collect();
        Self { triangles, moving, world, all }
    }
    fn scene(&self) -> Scene<'_> {
        Scene { world: &self.world, moving: &self.moving }
    }
}

/// The objects that `filter` accepts, without any tree or bounding box.
fn accepted(all: &[(ObjectId, Layers, Cloud)], filter: Filter) -> impl Iterator<Item = (ObjectId, Convex<'_>)> {
    all.iter()
        .filter(move |(id, layers, _)| layers.intersects(filter.layers) && filter.exclude != Some(*id))
        .map(|(id, _, c)| (*id, c.view()))
}

fn random_filter(rng: &mut Rng) -> Filter {
    let exclude = (rng.next() % 2 == 0).then(|| ObjectId::Moving((rng.next() % 6) as u32));
    Filter { layers: if rng.next() % 2 == 0 { Layers::ALL } else { Layers(1 + (rng.next() % 7) as u32) }, exclude }
}

fn nearest(hits: &mut [(f32, ObjectId)]) -> Option<(f32, ObjectId)> {
    hits.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    hits.first().copied()
}

/// How far the plane with normal `n` keeps `a` and `b` apart. A lower bound of the true gap for any
/// `n`, so it proves a gap without trusting GJK.
fn plane_gap(a: Convex, b: Convex, offset: DVec3, n: DVec3) -> f64 {
    let low = a.points.iter().map(|p| (*p + offset).dot(n)).fold(f64::INFINITY, f64::min);
    let high = b.points.iter().map(|p| p.dot(n)).fold(f64::NEG_INFINITY, f64::max);
    low - high - a.radius - b.radius
}

/// Ray against a triangle by plane crossing and three edge planes: not the method in `narrow`.
fn ray_triangle_oracle(o: DVec3, d: DVec3, t: &Triangle) -> Option<f64> {
    let [a, b, c] = t.points.map(|p| p.as_dvec3());
    let n = (b - a).cross(c - a);
    let dist = (a - o).dot(n) / d.dot(n);
    let p = o + d * dist;
    let side = |a: DVec3, b: DVec3| (b - a).cross(p - a).dot(n) >= 0.0;
    (dist >= 0.0 && side(a, b) && side(b, c) && side(c, a)).then_some(dist)
}

#[test]
fn rays_match_brute_force() {
    check_rays_match_brute_force(5);
}

#[test]
#[ignore = "large: see docs/ai/physics.md"]
fn large_rays_match_brute_force() {
    check_rays_match_brute_force(50);
}

fn check_rays_match_brute_force(scenes: usize) {
    let mut rng = Rng(1);
    let mut hits = 0;
    let mut inside = 0;
    for _ in 0..scenes {
        let objects = Objects::random(&mut rng, 120, 6, 6.0);
        for _ in 0..2200 {
            let (origin, dir) = (rng.vec(8.0), rng.vec(1.0));
            let (max, filter) = (rng.range(0.0, 25.0), random_filter(&mut rng));
            let unit = dir.as_dvec3().normalize();
            let point = [origin.as_dvec3()];
            let mut all = Vec::new();
            for (t, i) in objects.triangles.iter().zip(0..) {
                if t.layers.intersects(filter.layers) {
                    all.extend(ray_triangle_oracle(point[0], unit, t).map(|d| (d as f32, ObjectId::Triangle(i))));
                }
            }
            for (id, b) in accepted(&objects.all[objects.triangles.len()..], filter) {
                let ray = Convex { points: &point, radius: 0.0 };
                let hit = narrow::sweep(ray, b, unit, f64::from(max), false);
                all.extend(hit.map(|c| (c.distance as f32, id)));
            }
            all.retain(|h| h.0 <= max);
            let expected = nearest(&mut all);
            let got = objects.scene().raycast(origin, dir, max, filter);
            match (expected, got) {
                (None, None) => {}
                (Some((d, id)), Some(h)) => {
                    assert!((d - h.distance).abs() < 1e-5 && (id == h.object || d == 0.0), "{d} {id:?} {h:?}");
                    assert!((h.normal.length() - 1.0).abs() < 1e-5);
                    if h.started_inside {
                        inside += 1;
                    } else {
                        assert!(h.normal.dot(dir) <= 0.0);
                        assert!(h.point.distance(origin + unit.as_vec3() * h.distance) < 1e-4);
                    }
                    hits += 1;
                }
                other => panic!("{other:?} origin {origin} dir {dir} max {max}"),
            }
        }
    }
    println!("{} rays, {hits} hits, {inside} started inside", scenes * 2200);
    assert!(hits > scenes * 600 && inside > scenes * 4);
}

#[test]
fn sweeps_match_brute_force() {
    check_sweeps_match_brute_force(6);
}

#[test]
#[ignore = "large: see docs/ai/physics.md"]
fn large_sweeps_match_brute_force() {
    check_sweeps_match_brute_force(100);
}

fn check_sweeps_match_brute_force(scenes: usize) {
    let mut rng = Rng(2);
    let (mut hits, mut misses) = (0, 0);
    for _ in 0..scenes {
        let objects = Objects::random(&mut rng, 30, 6, 5.0);
        for _ in 0..220 {
            let (shape, pose, dir) = (rng.shape(), rng.pose(6.0), rng.vec(1.0));
            let (max, filter) = (rng.range(0.0, 12.0), random_filter(&mut rng));
            let unit = dir.as_dvec3().normalize();
            let a = shape.cloud(pose);
            let mut all = Vec::new();
            for (id, b) in accepted(&objects.all, filter) {
                let Some(c) = narrow::sweep(a.view(), b, unit, f64::from(max), false) else {
                    // Prove the miss: at no sampled place does the shape touch this object.
                    for i in 0..2 {
                        let offset = unit * f64::from(max) * f64::from(rng.range(0.0, 1.0));
                        let gap = narrow::gap(a.view(), b, offset);
                        let proven = plane_gap(a.view(), b, offset, gap.normalize_or_zero());
                        assert!(gap != DVec3::ZERO && proven > -1e-6, "miss {i}: gap {gap} proven {proven}");
                    }
                    misses += 1;
                    continue;
                };
                // Prove the hit: at the reported place a plane separates the shapes, motion goes
                // through it, and the shapes touch. The gap is convex, so nothing came earlier.
                if !c.inside {
                    let at = unit * c.distance;
                    let apart = plane_gap(a.view(), b, at, c.normal);
                    assert!(apart.abs() < 2.1e-5, "plane gap {apart} at {c:?}");
                    assert!(c.normal.dot(unit) < 0.0 || c.distance == 0.0);
                    let point = [c.point];
                    let point = Convex { points: &point, radius: 0.0 };
                    assert!(narrow::gap(point, b, DVec3::ZERO).length() < b.radius + 1e-6);
                    assert!(narrow::gap(point, a.view(), -at).length() < a.view().radius + 3e-5);
                }
                if c.distance as f32 <= max {
                    all.push((c.distance as f32, id));
                }
            }
            let expected = nearest(&mut all);
            let got = objects.scene().sweep(&shape, pose, dir, max, filter);
            assert_eq!(expected, got.map(|h| (h.distance, h.object)), "{shape:?} {pose:?} {dir} {max}");

            let mut several = [Hit::NONE; 5];
            let n = objects.scene().sweep_all(&shape, pose, dir, max, filter, &mut several);
            let several: Vec<_> = several[..n].iter().map(|h| (h.distance, h.object)).collect();
            assert_eq!(several, all[..all.len().min(5)]);
            hits += usize::from(expected.is_some());
        }
    }
    println!("{} sweeps, {hits} hits, {misses} object misses proven", scenes * 220);
    assert!(hits > scenes * 100);
}

/// Penetration depth of two cores over every possible separating axis: normals of all point
/// triples and cross products of all point pairs.
fn depth_oracle(a: &[DVec3], b: &[DVec3]) -> f64 {
    let normals = |p: &[DVec3]| {
        let mut out = Vec::new();
        for i in 0..p.len() {
            for j in 0..i {
                for k in 0..j {
                    out.push((p[j] - p[i]).cross(p[k] - p[i]));
                }
            }
        }
        out
    };
    let edges = |p: &[DVec3]| -> Vec<DVec3> { (0..p.len()).flat_map(|i| (0..i).map(move |j| p[i] - p[j])).collect() };
    let mut axes = normals(a);
    axes.extend(normals(b));
    for e in edges(a) {
        axes.extend(edges(b).iter().map(|f| e.cross(*f)));
    }
    let mut best = f64::INFINITY;
    for n in axes.into_iter().filter(|n| n.length() > 1e-9).map(|n| n.normalize()) {
        for n in [n, -n] {
            let (a, b) = (Convex { points: a, radius: 0.0 }, Convex { points: b, radius: 0.0 });
            best = best.min(-plane_gap(a, b, DVec3::ZERO, n));
        }
    }
    best
}

#[test]
fn overlaps_match_brute_force() {
    check_overlaps_match_brute_force(15);
}

#[test]
#[ignore = "large: see docs/ai/physics.md"]
fn large_overlaps_match_brute_force() {
    check_overlaps_match_brute_force(60);
}

fn check_overlaps_match_brute_force(scenes: usize) {
    let mut rng = Rng(3);
    let (mut found, mut deep) = (0, 0);
    for _ in 0..scenes {
        let objects = Objects::random(&mut rng, 50, 10, 4.0);
        for _ in 0..50 {
            let (shape, pose, filter) = (rng.shape(), rng.pose(4.0), random_filter(&mut rng));
            let a = shape.cloud(pose);
            let mut all = Vec::new();
            for (id, b) in accepted(&objects.all, filter) {
                let gap = narrow::gap(a.view(), b, DVec3::ZERO);
                let Some(c) = narrow::overlap(a.view(), b) else {
                    assert!(plane_gap(a.view(), b, DVec3::ZERO, gap.normalize()) > -1e-9);
                    continue;
                };
                // Moving out by the depth must end the overlap.
                let out = c.normal * c.distance;
                assert!(plane_gap(a.view(), b, out, c.normal) > -1e-6, "{c:?}");
                // And no shorter way exists.
                let radii = a.view().radius + b.radius;
                if gap == DVec3::ZERO {
                    let expected = depth_oracle(a.view().points, b.points) + radii;
                    assert!((c.distance - expected).abs() < 1e-5, "depth {} expected {expected}", c.distance);
                    deep += 1;
                } else {
                    assert!((c.distance - (radii - gap.length())).abs() < 1e-9);
                }
                all.push((-(c.distance as f32), id));
            }
            nearest(&mut all);
            let mut out = [Overlap::NONE; 6];
            let n = objects.scene().overlap(&shape, pose, filter, &mut out);
            let got: Vec<_> = out[..n].iter().map(|o| (-o.depth, o.object)).collect();
            assert_eq!(got, all[..all.len().min(6)]);
            found += n;
        }
    }
    println!("{} overlap queries, {found} results, {deep} with intersecting cores", scenes * 50);
    assert!(found > scenes * 33 && deep > scenes * 16);
}

fn floor_scene() -> StaticWorld {
    let mut t = Vec::new();
    quad(&mut t, v(-50.0, 0.0, -50.0), v(-50.0, 0.0, 50.0), v(50.0, 0.0, 50.0), v(50.0, 0.0, -50.0));
    StaticWorld::build(&t, &[Collider::new(7, Shape::cuboid(Vec3::ONE).unwrap(), Pose::at(v(5.0, 1.0, 0.0)))])
}

#[test]
fn exact_values() {
    let world = floor_scene();
    let scene = Scene { world: &world, moving: &[] };
    let h = scene.raycast(v(0.2, 3.0, 0.1), v(0.0, -2.0, 0.0), 10.0, Filter::ALL).unwrap();
    assert_eq!((h.distance, h.normal, h.started_inside), (3.0, Vec3::Y, false));
    // From below: triangles are two-sided and the normal faces the ray.
    let h = scene.raycast(v(0.2, -3.0, 0.1), Vec3::Y, 10.0, Filter::ALL).unwrap();
    assert_eq!((h.distance, h.normal), (3.0, Vec3::NEG_Y));
    let h = scene.raycast(v(0.0, 1.0, 0.0), Vec3::X, 10.0, Filter::ALL).unwrap();
    assert!((h.distance - 4.0).abs() < 1e-5);
    assert_eq!((h.normal, h.object), (Vec3::NEG_X, ObjectId::Solid(7)));
    assert_eq!(scene.raycast(v(0.0, 1.0, 0.0), Vec3::X, 3.99, Filter::ALL), None);

    let ball = Shape::sphere(0.5).unwrap();
    let h = scene.sweep(&ball, Pose::at(v(0.0, 1.0, 0.0)), Vec3::X, 10.0, Filter::ALL).unwrap();
    assert!((h.distance - 3.5).abs() < 1e-5 && h.point.distance(v(4.0, 1.0, 0.0)) < 1e-6);
    let cube = Shape::cuboid(Vec3::splat(0.5)).unwrap();
    let h = scene.sweep(&cube, Pose::at(v(0.0, 4.0, 0.0)), Vec3::NEG_Y, 10.0, Filter::ALL).unwrap();
    assert!((h.distance - 3.5).abs() < 1e-5 && h.normal.distance(Vec3::Y) < 1e-6);
}

#[test]
fn defined_edge_cases() {
    let world = floor_scene();
    let scene = Scene { world: &world, moving: &[] };
    let ball = Shape::sphere(0.5).unwrap();
    let in_box = v(5.0, 1.8, 0.0);
    let free = v(0.0, 3.0, 0.0);

    // Zero length or zero direction: a test in place.
    for (dir, max) in [(Vec3::ZERO, 5.0), (Vec3::X, 0.0), (Vec3::X, -1.0)] {
        let h = scene.raycast(in_box, dir, max, Filter::ALL).unwrap();
        assert!(h.started_inside && h.distance == 0.0 && h.normal.distance(Vec3::Y) < 1e-6);
        assert!(h.point.distance(v(5.0, 2.0, 0.0)) < 1e-5);
        assert_eq!(scene.raycast(free, dir, max, Filter::ALL), None);
        assert!(scene.sweep(&ball, Pose::at(in_box), dir, max, Filter::ALL).unwrap().started_inside);
        assert_eq!(scene.sweep(&ball, Pose::at(free), dir, max, Filter::ALL), None);
    }

    // Touching: blocked going in, free along and away.
    let resting = Pose::at(v(0.0, 0.5, 0.0));
    let down = scene.sweep(&ball, resting, Vec3::NEG_Y, 1.0, Filter::ALL).unwrap();
    assert_eq!((down.distance, down.started_inside), (0.0, false));
    assert_eq!(scene.sweep(&ball, resting, Vec3::X, 1.0, Filter::ALL), None);
    assert_eq!(scene.sweep(&ball, resting, Vec3::Y, 1.0, Filter::ALL), None);

    // Grazing the top of the box (y = 2): contact within 0.01 mm, a miss beyond it.
    let graze = |y: f32| scene.sweep(&ball, Pose::at(v(0.0, y, 0.0)), Vec3::X, 10.0, Filter::ALL);
    assert!(graze(2.4999).is_some() && graze(2.5001).is_none());

    // A ray in the plane of a triangle misses it; a start on the triangle hits at 0.
    assert_eq!(scene.raycast(v(-60.0, 0.0, 0.3), Vec3::X, 20.0, Filter::ALL), None);
    assert_eq!(scene.raycast(v(1.0, 0.0, 0.3), Vec3::NEG_Y, 20.0, Filter::ALL).unwrap().distance, 0.0);

    // Bad input finds nothing. Infinite reach works.
    let nan = Vec3::splat(f32::NAN);
    assert_eq!(scene.raycast(nan, Vec3::X, 1.0, Filter::ALL), None);
    assert_eq!(scene.raycast(free, nan, 1.0, Filter::ALL), None);
    assert_eq!(scene.raycast(free, Vec3::NEG_Y, f32::NAN, Filter::ALL), None);
    assert_eq!(scene.sweep(&ball, Pose::at(nan), Vec3::X, 1.0, Filter::ALL), None);
    assert_eq!(scene.overlap(&ball, Pose::at(nan), Filter::ALL, &mut [Overlap::NONE]), 0);
    assert_eq!(scene.raycast(free, Vec3::NEG_Y, f32::INFINITY, Filter::ALL).unwrap().distance, 3.0);
    let lost = [Collider::new(1, ball.clone(), Pose::at(nan))];
    let broken = Scene { world: &world, moving: &lost };
    assert_eq!(broken.raycast(free, Vec3::NEG_Y, 9.0, Filter::ALL).unwrap().distance, 3.0);
    assert_eq!(scene.raycast(free, Vec3::NEG_Y, 9.0, Layers::NONE), None);
    assert_eq!(scene.sweep_all(&ball, resting, Vec3::NEG_Y, 1.0, Filter::ALL, &mut []), 0);
}

#[test]
fn rays_cannot_slip_between_triangles() {
    // A bumpy 40 x 40 grid; every ray aims exactly at an edge or a corner.
    let height = |x: i32, z: i32| v(x as f32 * 0.37, ((x * 7 + z * 13) % 5) as f32 * 0.11, z as f32 * 0.41);
    let mut t = Vec::new();
    for x in 0..40 {
        for z in 0..40 {
            quad(&mut t, height(x, z), height(x, z + 1), height(x + 1, z + 1), height(x + 1, z));
        }
    }
    let world = StaticWorld::build(&t, &[]);
    let scene = Scene { world: &world, moving: &[] };
    let mut rng = Rng(4);
    for _ in 0..50_000 {
        let (x, z) = (1 + (rng.next() % 38) as i32, 1 + (rng.next() % 38) as i32);
        let other = [(1, 0), (0, 1), (1, 1), (0, 0)][(rng.next() % 4) as usize];
        let target = height(x, z).lerp(height(x + other.0, z + other.1), rng.range(0.0, 1.0));
        let from = target + v(rng.range(-3.0, 3.0), 30.0, rng.range(-3.0, 3.0));
        assert!(scene.raycast(from, target - from, 40.0, Filter::ALL).is_some(), "slipped at {target}");
    }
}

#[test]
fn bad_triangles_are_skipped() {
    let p = v(1.0, 2.0, 3.0);
    let good = Triangle::new(v(-1.0, 0.0, -1.0), v(-1.0, 0.0, 1.0), v(2.0, 0.0, 0.0));
    let world = StaticWorld::build(
        &[
            Triangle::new(p, p, p),
            Triangle::new(p, p * 2.0, p * 3.0),
            Triangle::new(p, v(f32::NAN, 0.0, 0.0), Vec3::ZERO),
            Triangle::new(p, v(f32::INFINITY, 0.0, 0.0), Vec3::ZERO),
            good,
        ],
        &[],
    );
    assert_eq!(world.skipped_triangles(), 4);
    let h = Scene { world: &world, moving: &[] }.raycast(Vec3::Y, Vec3::NEG_Y, 5.0, Filter::ALL).unwrap();
    assert_eq!(h.object, ObjectId::Triangle(4));
    // Many identical boxes: no split plane exists, the tree must still build.
    let same = StaticWorld::build(&vec![good; 500], &[]);
    assert!(Scene { world: &same, moving: &[] }.raycast(Vec3::Y, Vec3::NEG_Y, 5.0, Filter::ALL).is_some());
}

#[test]
fn shapes_are_validated() {
    assert!(Shape::sphere(0.0).is_err() && Shape::sphere(f32::NAN).is_err());
    assert!(Shape::capsule(0.5, 0.9).is_err() && Shape::capsule(0.5, 1.0).is_ok());
    assert!(Shape::cuboid(v(1.0, -1.0, 1.0)).is_err());
    let square = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::X + Vec3::Y];
    assert_eq!(Shape::hull(&square).unwrap_err().info.code, "E0501");
    assert!(Shape::hull(&square[..3]).is_err());
    assert!(Shape::hull(&[square[0], square[1], square[2], Vec3::Z]).is_ok());
    assert!(Shape::hull(&vec![Vec3::X; 33]).is_err() && Shape::hull(&vec![Vec3::X; 32]).is_err());
}

#[test]
fn queries_do_not_allocate() {
    let mut rng = Rng(5);
    let objects = Objects::random(&mut rng, 300, 20, 5.0);
    let scene = objects.scene();
    let shapes: Vec<Shape> = (0..64).map(|_| rng.shape()).collect();
    crate::core::measure::section_begin();
    let mut results = 0;
    for shape in &shapes {
        let (pose, dir) = (rng.pose(5.0), rng.vec(1.0));
        results += usize::from(scene.raycast(pose.position(), dir, 9.0, Filter::ALL).is_some());
        results += usize::from(scene.sweep(shape, pose, dir, 9.0, Filter::ALL).is_some());
        results += scene.sweep_all(shape, pose, dir, 9.0, Filter::ALL, &mut [Hit::NONE; 8]);
        results += scene.overlap(shape, pose, Filter::ALL, &mut [Overlap::NONE; 8]);
    }
    assert_eq!(crate::core::measure::section_end(), 0);
    assert!(results > 100);
}
