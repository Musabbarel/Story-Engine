//! The coarse detail level of a mesh: a second index list over the same vertices.

use std::collections::HashMap;

use glam::Vec3;

use crate::render::resource::{Vertex, bounds};

/// Cells along the longest side of the bounding box, coarse to fine.
const CELLS: [f32; 5] = [6.0, 8.0, 12.0, 16.0, 24.0];
/// Part of the surface that must survive. Arms and legs that fall together lose far more, smooth snow far less.
const LEAST_AREA: f32 = 0.80;

/// Triangles that stay when all vertices inside one cell of a grid move onto one of them. Takes the coarsest grid
/// that keeps the shape. Empty when none saves 40%: then a second level is not worth it. For
/// `MeshDesc::low_indices`. Panics on an index without a vertex.
pub fn coarse_indices(vertices: &[Vertex], indices: &[u32]) -> Vec<u32> {
    if vertices.is_empty() {
        return Vec::new();
    }
    let least = area(vertices, indices) * LEAST_AREA;
    let part = parts(vertices, indices);
    let grids = CELLS.iter().map(|&cells| merged(vertices, indices, &part, cells));
    let worth = |low: &Vec<u32>| low.len() * 10 <= indices.len() * 6;
    grids.take_while(worth).find(|low| area(vertices, low) >= least).unwrap_or_default()
}

fn position(vertices: &[Vertex], i: u32) -> Vec3 {
    Vec3::from_array(vertices[i as usize].pos)
}

fn area(vertices: &[Vertex], indices: &[u32]) -> f32 {
    let corners = indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| position(vertices, i)));
    corners.map(|[a, b, c]| (b - a).cross(c - a).length() * 0.5).sum()
}

/// Number of the connected part each vertex belongs to. Corners at the same place count as connected. Parts stay
/// apart because they often use different areas of the texture, and what lies between would show.
fn parts(vertices: &[Vertex], indices: &[u32]) -> Vec<u32> {
    let mut up: Vec<u32> = (0..vertices.len() as u32).collect();
    fn root(up: &mut [u32], mut i: u32) -> u32 {
        while up[i as usize] != i {
            up[i as usize] = up[up[i as usize] as usize];
            i = up[i as usize];
        }
        i
    }
    let mut join = |a: u32, b: u32| {
        let (a, b) = (root(&mut up, a), root(&mut up, b));
        up[a.max(b) as usize] = a.min(b);
    };
    let mut first: HashMap<[u32; 3], u32> = HashMap::new();
    for (i, v) in vertices.iter().enumerate() {
        join(i as u32, *first.entry(v.pos.map(f32::to_bits)).or_insert(i as u32));
    }
    for t in indices.as_chunks::<3>().0 {
        join(t[0], t[1]);
        join(t[1], t[2]);
    }
    (0..vertices.len() as u32).map(|i| root(&mut up, i)).collect()
}

fn merged(vertices: &[Vertex], indices: &[u32], part: &[u32], cells: f32) -> Vec<u32> {
    let (min, max, _) = bounds(vertices);
    let cell = ((max - min).max_element() / cells).max(1e-6);
    let mut members: HashMap<(u32, [i32; 3]), Vec<u32>> = HashMap::new();
    let mut used = vec![false; vertices.len()];
    indices.iter().for_each(|&i| used[i as usize] = true);
    for i in (0..vertices.len() as u32).filter(|&i| used[i as usize]) {
        let at = ((position(vertices, i) - min) / cell).floor().as_ivec3().to_array();
        members.entry((part[i as usize], at)).or_default().push(i);
    }
    let mut centers: HashMap<u32, (Vec3, f32)> = HashMap::new();
    for i in (0..vertices.len() as u32).filter(|&i| used[i as usize]) {
        let (sum, count) = centers.entry(part[i as usize]).or_default();
        (*sum, *count) = (*sum + position(vertices, i), *count + 1.0);
    }
    let mut moved: Vec<u32> = (0..vertices.len() as u32).collect();
    for ((part, _), members) in &members {
        let (sum, count) = centers[part];
        let distance = |i: &u32| position(vertices, *i).distance_squared(sum / count);
        // The outermost keeps the outline from shrinking. The first of equals, so that the result does not depend on
        // the order of the map.
        let kept = members.iter().max_by(|a, b| distance(a).total_cmp(&distance(b)).then(b.cmp(a)));
        let kept = *kept.expect("a cell has members");
        members.iter().for_each(|&i| moved[i as usize] = kept);
    }
    let triangles = indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| moved[i as usize]));
    triangles.filter(|[a, b, c]| a != b && b != c && c != a).flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::models::person;
    use crate::render::scene::{build_box_mesh, build_curved_patch_mesh};
    use glam::Vec2;

    #[test]
    fn dense_meshes_shrink_keep_their_shape_and_simple_ones_have_no_second_level() {
        let (v, i) = build_curved_patch_mesh(5000);
        let low = coarse_indices(&v, &i);
        assert!(!low.is_empty() && low.len() < i.len() / 5, "{} of {}", low.len(), i.len());
        assert_eq!(low, coarse_indices(&v, &i), "deterministic");
        let p = person();
        let low = coarse_indices(&p.vertices, &p.indices);
        assert!(!low.is_empty() && area(&p.vertices, &low) >= LEAST_AREA * area(&p.vertices, &p.indices));
        let (v, i) = build_box_mesh(Vec3::ONE, Vec2::ONE);
        assert!(coarse_indices(&v, &i).is_empty());
        assert!(coarse_indices(&[], &[]).is_empty());
    }
}
