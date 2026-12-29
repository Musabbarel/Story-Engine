//! Bounding volume hierarchy over boxes: binned surface-area build, stack traversal.

use glam::{Vec3, Vec3A, Vec4};

use super::shape::Aabb;

/// 32 bytes, so a pair of siblings fills one cache line.
/// Leaf: `count > 0`, items `first .. first + count`. Inner: children at `first` and `first + 1`.
///
/// `first` and `count` sit in the fourth lanes as whole numbers, exact up to 2^24. That lets each
/// corner load as one SIMD register.
#[derive(Clone, Copy, Debug)]
struct Node {
    min_and_first: Vec4,
    max_and_count: Vec4,
}

/// Whole numbers up to here are exact in f32. A tree has at most two nodes per item.
const MAX_ITEMS: usize = 1 << 23;

impl Node {
    fn first(&self) -> usize {
        self.min_and_first.w as usize
    }
    fn count(&self) -> usize {
        self.max_and_count.w as usize
    }
}

const LEAF_ITEMS: usize = 4;
const BINS: usize = 12;
/// Below this depth nodes are split in half, which bounds the depth at `HALVE_DEPTH + 32`.
const HALVE_DEPTH: usize = 30;
const STACK: usize = 64;
/// Boxes are grown by this much, in metres, so rounding never hides a grazing contact.
const PAD: f32 = 1e-3;

#[derive(Clone, Debug, Default)]
pub(super) struct Bvh {
    nodes: Vec<Node>,
}

/// Distance along the ray where it enters the box, if it does so before `max`.
#[inline]
fn enter(origin: Vec3A, inv_dir: Vec3A, max: f32, min_corner: Vec3A, max_corner: Vec3A) -> Option<f32> {
    let a = (min_corner - origin) * inv_dir;
    let b = (max_corner - origin) * inv_dir;
    let near = a.min(b).max_element().max(0.0);
    let far = a.max(b).min_element().min(max);
    (near <= far).then_some(near)
}

/// A box of half size `half` moving from `center` along `dir`; a ray when `half` is zero.
#[derive(Clone, Copy)]
pub(super) struct MovingBox {
    center: Vec3A,
    inv_dir: Vec3A,
    half: Vec3A,
}

impl MovingBox {
    pub fn new(center: Vec3, half: Vec3, dir: Vec3) -> Self {
        // A zero component becomes a tiny one: it moves less than 1 um over 1 km and avoids 0 * inf.
        let inv = |d: f32| if d.abs() < 1e-9 { 1e9 } else { 1.0 / d };
        let inv_dir = Vec3A::new(inv(dir.x), inv(dir.y), inv(dir.z));
        Self { center: center.into(), inv_dir, half: Vec3A::from(half) + Vec3A::splat(PAD) }
    }
    #[inline]
    pub fn enter(&self, max: f32, target: &Aabb) -> Option<f32> {
        enter(self.center, self.inv_dir, max, Vec3A::from(target.min) - self.half, Vec3A::from(target.max) + self.half)
    }
    #[inline]
    fn enter_node(&self, max: f32, n: &Node) -> Option<f32> {
        enter(
            self.center,
            self.inv_dir,
            max,
            Vec3A::from_vec4(n.min_and_first) - self.half,
            Vec3A::from_vec4(n.max_and_count) + self.half,
        )
    }
}

impl Bvh {
    /// Returns the tree and the order the items must be stored in.
    pub fn build(boxes: &[Aabb]) -> (Self, Vec<u32>) {
        assert!(boxes.len() <= MAX_ITEMS, "{} collision objects, at most {MAX_ITEMS} fit", boxes.len());
        let mut order: Vec<u32> = (0..boxes.len() as u32).collect();
        let mut nodes = Vec::with_capacity(boxes.len());
        if !boxes.is_empty() {
            nodes.push(leaf(boxes, &order, 0));
            split(&mut nodes, 0, boxes, &mut order, 0, 0);
        }
        nodes.shrink_to_fit();
        (Self { nodes }, order)
    }

    /// Visits the leaves the moving box touches, near ones first. `visit` gets the item range and
    /// the current limit, and returns the limit for the rest of the walk.
    pub fn walk(&self, moving: &MovingBox, mut max: f32, mut visit: impl FnMut(std::ops::Range<usize>, f32) -> f32) {
        let Some(root) = self.nodes.first() else { return };
        let Some(root_enter) = moving.enter_node(max, root) else { return };
        let mut stack = [(0u32, 0f32); STACK];
        stack[0] = (0, root_enter);
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let (index, enter) = stack[top];
            if enter > max {
                continue;
            }
            let node = &self.nodes[index as usize];
            let first = node.first();
            if node.count() > 0 {
                max = visit(first..first + node.count(), max);
                continue;
            }
            let l = moving.enter_node(max, &self.nodes[first]).map(|e| (first as u32, e));
            let r = moving.enter_node(max, &self.nodes[first + 1]).map(|e| (first as u32 + 1, e));
            let (near, far) = match (l, r) {
                (Some(a), Some(b)) if b.1 < a.1 => (r, l),
                _ => (l, r),
            };
            for child in [far, near].into_iter().flatten() {
                stack[top] = child;
                top += 1;
            }
        }
    }
}

fn leaf(boxes: &[Aabb], items: &[u32], first: usize) -> Node {
    let b = items.iter().fold(Aabb::EMPTY, |b, &i| b.union(boxes[i as usize]));
    Node { min_and_first: b.min.extend(first as f32), max_and_count: b.max.extend(items.len() as f32) }
}

fn split(nodes: &mut Vec<Node>, at: usize, boxes: &[Aabb], items: &mut [u32], first: usize, depth: usize) {
    if items.len() <= LEAF_ITEMS {
        return;
    }
    let mid = if depth < HALVE_DEPTH { partition(boxes, items) } else { None }.unwrap_or(items.len() / 2);
    let (left, right) = items.split_at_mut(mid);
    let child = nodes.len();
    nodes.push(leaf(boxes, left, first));
    nodes.push(leaf(boxes, right, first + mid));
    (nodes[at].min_and_first.w, nodes[at].max_and_count.w) = (child as f32, 0.0);
    split(nodes, child, boxes, left, first, depth + 1);
    split(nodes, child + 1, boxes, right, first + mid, depth + 1);
}

/// Reorders `items` around the cheapest of the binned split planes and returns the split point.
/// `None` when all centres coincide.
fn partition(boxes: &[Aabb], items: &mut [u32]) -> Option<usize> {
    let center = |i: u32| boxes[i as usize].center();
    let c = items.iter().fold(Aabb::EMPTY, |b, &i| b.union(Aabb { min: center(i), max: center(i) }));
    let extent = c.max - c.min;
    let bin =
        |i: u32, axis: usize| (((center(i)[axis] - c.min[axis]) / extent[axis] * BINS as f32) as usize).min(BINS - 1);
    let mut best = (f32::INFINITY, 0, 0);
    for axis in (0..3).filter(|&a| extent[a] > 0.0) {
        let mut bins = [(Aabb::EMPTY, 0usize); BINS];
        for &i in items.iter() {
            let b = &mut bins[bin(i, axis)];
            *b = (b.0.union(boxes[i as usize]), b.1 + 1);
        }
        let join = |a: (Aabb, usize), b: &(Aabb, usize)| (a.0.union(b.0), a.1 + b.1);
        for plane in 1..BINS {
            let l = bins[..plane].iter().fold((Aabb::EMPTY, 0), join);
            let r = bins[plane..].iter().fold((Aabb::EMPTY, 0), join);
            if l.1 > 0 && r.1 > 0 {
                let cost = l.0.half_area() * l.1 as f32 + r.0.half_area() * r.1 as f32;
                if cost < best.0 {
                    best = (cost, axis, plane);
                }
            }
        }
    }
    let (cost, axis, plane) = best;
    if cost == f32::INFINITY {
        return None;
    }
    let mut mid = 0;
    for i in 0..items.len() {
        if bin(items[i], axis) < plane {
            items.swap(i, mid);
            mid += 1;
        }
    }
    Some(mid)
}
