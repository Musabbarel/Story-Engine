//! The static world and every query against it and the moving colliders.

use glam::{DVec3, Vec3};

use super::bvh::{Bvh, MovingBox};
use super::narrow::{self, Contact, Convex};
use super::shape::{Aabb, Collider, Layers, Pose, Shape, SurfaceId};

/// One triangle of the static world. Both sides collide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Triangle {
    pub points: [Vec3; 3],
    pub layers: Layers,
    pub surface: SurfaceId,
}

impl Triangle {
    /// Layer `DEFAULT`, surface 0.
    pub const fn new(a: Vec3, b: Vec3, c: Vec3) -> Self {
        Self { points: [a, b, c], layers: Layers::DEFAULT, surface: SurfaceId(0) }
    }

    fn is_degenerate(&self) -> bool {
        let [a, b, c] = self.points.map(|p| p.as_dvec3());
        let longest = (b - a).length_squared().max((c - b).length_squared()).max((a - c).length_squared());
        let area = (b - a).cross(c - a).length();
        !area.is_finite() || area <= 1e-7 * longest
    }
}

/// What a query found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectId {
    /// Index into the triangles given to `StaticWorld::build`.
    Triangle(u32),
    /// `Collider::id` of a static solid.
    Solid(u32),
    /// `Collider::id` of a moving collider.
    Moving(u32),
}

/// Which objects a query sees. `Layers` converts into a filter without an exclusion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filter {
    pub layers: Layers,
    /// One object to skip, usually the one that asks.
    pub exclude: Option<ObjectId>,
}

impl Filter {
    pub const ALL: Self = Self { layers: Layers::ALL, exclude: None };

    fn accepts(&self, layers: Layers, id: ObjectId) -> bool {
        self.layers.intersects(layers) && self.exclude != Some(id)
    }
}

impl From<Layers> for Filter {
    fn from(layers: Layers) -> Self {
        Self { layers, exclude: None }
    }
}

/// Result of a raycast or a sweep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Metres travelled until contact. 0 when `started_inside`.
    pub distance: f32,
    /// Contact point on the surface of the object that was hit.
    pub point: Vec3,
    /// Unit vector from the object towards the query. When `started_inside`: the shortest way out.
    pub normal: Vec3,
    pub object: ObjectId,
    pub surface: SurfaceId,
    pub started_inside: bool,
}

/// Result of an overlap test.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overlap {
    /// Moving the tested shape by `normal * depth` ends the overlap with this object.
    pub depth: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub object: ObjectId,
    pub surface: SurfaceId,
}

impl Hit {
    /// Placeholder for result buffers: `[Hit::NONE; 8]`.
    pub const NONE: Self = Self {
        distance: f32::INFINITY,
        point: Vec3::ZERO,
        normal: Vec3::Y,
        object: ObjectId::Triangle(u32::MAX),
        surface: SurfaceId(0),
        started_inside: false,
    };
}

impl Overlap {
    /// Placeholder for result buffers: `[Overlap::NONE; 8]`.
    pub const NONE: Self = Self {
        depth: 0.0,
        point: Vec3::ZERO,
        normal: Vec3::Y,
        object: ObjectId::Triangle(u32::MAX),
        surface: SurfaceId(0),
    };
}

/// Geometry that never moves. Built once while loading; the arrays are flat and pointer-free apart
/// from hull points.
#[derive(Clone, Debug, Default)]
pub struct StaticWorld {
    /// In leaf order, with the index the caller knows.
    triangles: Vec<(Triangle, u32)>,
    triangle_tree: Bvh,
    solids: Vec<Collider>,
    solid_tree: Bvh,
    skipped: usize,
}

impl StaticWorld {
    /// Allocates. Triangles without area or with non-finite points are left out and counted in
    /// `skipped_triangles`; the others keep their index.
    pub fn build(triangles: &[Triangle], solids: &[Collider]) -> Self {
        let kept: Vec<(Triangle, u32)> = triangles.iter().copied().zip(0..).filter(|t| !t.0.is_degenerate()).collect();
        let boxes: Vec<Aabb> = kept.iter().map(|t| Aabb::around(&t.0.points)).collect();
        let (triangle_tree, order) = Bvh::build(&boxes);
        let skipped = triangles.len() - kept.len();
        let triangles = order.iter().map(|&i| kept[i as usize]).collect();

        let placed: Vec<&Collider> = solids.iter().filter(|c| is_placed(c)).collect();
        let boxes: Vec<Aabb> = placed.iter().map(|c| c.aabb()).collect();
        let (solid_tree, order) = Bvh::build(&boxes);
        let solids = order.iter().map(|&i| placed[i as usize].clone()).collect();
        Self { triangles, triangle_tree, solids, solid_tree, skipped }
    }

    pub fn skipped_triangles(&self) -> usize {
        self.skipped
    }
}

/// False for a collider whose pose is not finite. Such a collider is never hit.
fn is_placed(c: &Collider) -> bool {
    let b = c.aabb();
    b.min.is_finite() && b.max.is_finite()
}

/// Everything a query looks at. Cheap to copy; make one per step.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub world: &'a StaticWorld,
    pub moving: &'a [Collider],
}

enum Target<'a> {
    Triangle(&'a [Vec3; 3]),
    Solid(&'a Collider),
}

/// The best `out.len()` results so far, best first.
struct Best<'o, T> {
    out: &'o mut [T],
    len: usize,
    better: fn(&T, &T) -> bool,
}

impl<T: Copy> Best<'_, T> {
    fn add(&mut self, item: T) {
        let mut i = if self.len < self.out.len() {
            self.len += 1;
            self.len - 1
        } else if self.out.last().is_some_and(|worst| (self.better)(&item, worst)) {
            self.len - 1
        } else {
            return;
        };
        while i > 0 && (self.better)(&item, &self.out[i - 1]) {
            self.out[i] = self.out[i - 1];
            i -= 1;
        }
        self.out[i] = item;
    }
}

/// Direction as a unit vector and a usable distance; `None` when the input is not finite.
/// A zero direction or a distance of zero or less becomes a test in place.
fn travel(dir: Vec3, max: f32) -> Option<(DVec3, f32)> {
    if !dir.is_finite() || max.is_nan() {
        return None;
    }
    let unit = dir.as_dvec3().normalize_or_zero();
    Some(if unit == DVec3::ZERO || max <= 0.0 { (DVec3::ZERO, 0.0) } else { (unit, max.min(f32::MAX)) })
}

impl Scene<'_> {
    /// Closest hit of a ray. `dir` need not be a unit vector.
    ///
    /// A start inside a solid gives distance 0 and `started_inside`. Triangles have no inside.
    /// A zero `dir` or `max` only tests the start point.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max: f32, filter: impl Into<Filter>) -> Option<Hit> {
        let (unit, max) = travel(dir, max).filter(|_| origin.is_finite())?;
        let from = [origin.as_dvec3()];
        let ray = Convex { points: &from, radius: 0.0 };
        let path = MovingBox::new(origin, Vec3::ZERO, unit.as_vec3());
        let mut out = [Hit::NONE];
        let len = self.cast(path, max, filter.into(), &mut out, |target, max| match target {
            Target::Triangle(t) => {
                let t = t.map(|p| p.as_dvec3());
                let distance = narrow::ray_triangle(from[0], unit, max, &t)?;
                let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize();
                let normal = if n.dot(unit) > 0.0 { -n } else { n };
                Some(Contact { distance, normal, point: from[0] + unit * distance, inside: false })
            }
            Target::Solid(c) => narrow::sweep(ray, c.shape().cloud(c.pose()).view(), unit, max, false),
        });
        out[..len].first().copied()
    }

    /// First contact of `shape` moved from `pose` along `dir` without turning.
    ///
    /// A start in overlap gives distance 0 and `started_inside`. A shape that only touches at the
    /// start is hit if it moves in, and free if it slides along or moves away. Passing within
    /// 0.01 mm counts as contact. A zero `dir` or `max` only tests for overlap at `pose`.
    pub fn sweep(&self, shape: &Shape, pose: Pose, dir: Vec3, max: f32, filter: impl Into<Filter>) -> Option<Hit> {
        let mut out = [Hit::NONE];
        let len = self.sweep_into(shape, pose, dir, max, filter.into(), &mut out, false);
        out[..len].first().copied()
    }

    /// Like `sweep`, but fills `out` with the first contact of each object, nearest first, and
    /// returns how many there are. When `out` is too small the nearest ones are kept.
    pub fn sweep_all(
        &self,
        shape: &Shape,
        pose: Pose,
        dir: Vec3,
        max: f32,
        filter: impl Into<Filter>,
        out: &mut [Hit],
    ) -> usize {
        self.sweep_into(shape, pose, dir, max, filter.into(), out, false)
    }

    /// Sweep for the character: an overlap at the start blocks only motion that makes it deeper.
    pub(super) fn sweep_free(&self, shape: &Shape, pose: Pose, dir: Vec3, max: f32, filter: Filter) -> Option<Hit> {
        let mut out = [Hit::NONE];
        let len = self.sweep_into(shape, pose, dir, max, filter, &mut out, true);
        out[..len].first().copied()
    }

    #[allow(clippy::too_many_arguments)]
    fn sweep_into(
        &self,
        shape: &Shape,
        pose: Pose,
        dir: Vec3,
        max: f32,
        filter: Filter,
        out: &mut [Hit],
        ignore_leaving: bool,
    ) -> usize {
        let bounds = shape.aabb(pose);
        let usable = bounds.min.is_finite() && bounds.max.is_finite();
        let Some((unit, max)) = travel(dir, max).filter(|_| usable) else { return 0 };
        let cloud = shape.cloud(pose);
        let path = MovingBox::new(bounds.center(), bounds.half(), unit.as_vec3());
        self.cast(path, max, filter, out, |target, max| {
            // The boxes in the tree hold up to four triangles; their own boxes rule most of them out.
            if let Target::Triangle(t) = target {
                path.enter(max as f32, &Aabb::around(t))?;
            }
            against(target, |b| narrow::sweep(cloud.view(), b, unit, max, ignore_leaving))
        })
    }

    /// Fills `out` with the objects that overlap `shape` at `pose`, deepest first, and returns how
    /// many there are. When `out` is too small the deepest ones are kept.
    pub fn overlap(&self, shape: &Shape, pose: Pose, filter: impl Into<Filter>, out: &mut [Overlap]) -> usize {
        let bounds = shape.aabb(pose);
        if !(bounds.min.is_finite() && bounds.max.is_finite()) || out.is_empty() {
            return 0;
        }
        let cloud = shape.cloud(pose);
        let mut best = Best {
            out,
            len: 0,
            better: |a: &Overlap, b: &Overlap| a.depth > b.depth || (a.depth == b.depth && a.object < b.object),
        };
        let path = MovingBox::new(bounds.center(), bounds.half(), Vec3::ZERO);
        self.visit(path, 0.0, filter.into(), |target, object, surface, max| {
            if let Some(c) = against(target, |b| narrow::overlap(cloud.view(), b)) {
                best.add(Overlap {
                    depth: c.distance as f32,
                    point: c.point.as_vec3(),
                    normal: c.normal.as_vec3(),
                    object,
                    surface,
                });
            }
            max
        });
        best.len
    }

    /// Collects the nearest hits that `test` finds along `path`. Equal distances: lowest object first.
    fn cast(
        &self,
        path: MovingBox,
        max: f32,
        filter: Filter,
        out: &mut [Hit],
        test: impl Fn(Target, f64) -> Option<Contact>,
    ) -> usize {
        if out.is_empty() {
            return 0;
        }
        let mut best = Best {
            out,
            len: 0,
            better: |a: &Hit, b: &Hit| a.distance < b.distance || (a.distance == b.distance && a.object < b.object),
        };
        self.visit(path, max, filter, |target, object, surface, max| {
            // One f32 step wider, so an equally near object is not lost to rounding.
            let hit = test(target, f64::from(max.next_up()));
            if let Some(c) = hit.filter(|c| c.distance as f32 <= max) {
                best.add(Hit {
                    distance: c.distance as f32,
                    point: c.point.as_vec3(),
                    normal: c.normal.as_vec3(),
                    object,
                    surface,
                    started_inside: c.inside,
                });
            }
            // Once the buffer is full, only something nearer than its last entry matters.
            if best.len == best.out.len() { best.out[best.len - 1].distance } else { max }
        });
        best.len
    }

    /// Calls `f(target, id, surface, limit)` for each object whose box `path` touches within the
    /// limit; `f` returns the new limit.
    fn visit(
        &self,
        path: MovingBox,
        mut max: f32,
        filter: Filter,
        mut f: impl FnMut(Target, ObjectId, SurfaceId, f32) -> f32,
    ) {
        let mut solids = |list: &[Collider], id: fn(u32) -> ObjectId, mut max: f32| {
            for c in list {
                let id = id(c.id);
                if filter.accepts(c.layers, id) && path.enter(max, &c.aabb()).is_some() && is_placed(c) {
                    max = f(Target::Solid(c), id, c.surface, max);
                }
            }
            max
        };
        max = solids(self.moving, ObjectId::Moving, max);
        self.world.solid_tree.walk(&path, max, |range, limit| {
            max = solids(&self.world.solids[range], ObjectId::Solid, limit);
            max
        });
        self.world.triangle_tree.walk(&path, max, |range, mut max| {
            for (t, index) in &self.world.triangles[range] {
                let id = ObjectId::Triangle(*index);
                if filter.accepts(t.layers, id) {
                    max = f(Target::Triangle(&t.points), id, t.surface, max);
                }
            }
            max
        });
    }
}

/// Runs `f` with the target as a convex shape.
fn against(target: Target, f: impl FnOnce(Convex) -> Option<Contact>) -> Option<Contact> {
    match target {
        Target::Triangle(t) => f(Convex { points: &t.map(|p| p.as_dvec3()), radius: 0.0 }),
        Target::Solid(c) => f(c.shape().cloud(c.pose()).view()),
    }
}
