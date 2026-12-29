//! A* over the author's waypoint links. No heap use: every array lives on the stack.

use glam::Vec3;

use super::MAX_POINTS;

/// Writes into `out` the cheapest chain of points from one of `sources` (point, cost of reaching it)
/// to `goal`. `blocked(a, b)` removes a link. `out` needs capacity for `MAX_POINTS`.
pub(super) fn path(
    points: &[(String, Vec3)],
    links: &[u128],
    sources: &[(u8, f32)],
    goal: u8,
    blocked: impl Fn(u8, u8) -> bool,
    out: &mut Vec<u8>,
) -> bool {
    out.clear();
    let target = points[usize::from(goal)].1;
    let mut cost = [f32::INFINITY; MAX_POINTS];
    let mut from = [u8::MAX; MAX_POINTS];
    let (mut open, mut closed) = (0u128, 0u128);
    for &(p, c) in sources {
        cost[usize::from(p)] = cost[usize::from(p)].min(c);
        open |= 1 << p;
    }
    while open != 0 {
        let (mut best, mut score) = (0, f32::INFINITY);
        let mut rest = open;
        while rest != 0 {
            let i = rest.trailing_zeros() as usize;
            rest &= rest - 1;
            let s = cost[i] + points[i].1.distance(target);
            if s < score {
                (best, score) = (i, s);
            }
        }
        if best == usize::from(goal) {
            let mut at = goal;
            while at != u8::MAX {
                out.push(at);
                at = from[usize::from(at)];
            }
            out.reverse();
            return true;
        }
        open &= !(1 << best);
        closed |= 1 << best;
        let mut next = links[best] & !closed;
        while next != 0 {
            let n = next.trailing_zeros() as usize;
            next &= next - 1;
            if blocked(best as u8, n as u8) {
                continue;
            }
            let c = cost[best] + points[best].1.distance(points[n].1);
            if c < cost[n] {
                (cost[n], from[n]) = (c, best as u8);
                open |= 1 << n;
            }
        }
    }
    false
}
