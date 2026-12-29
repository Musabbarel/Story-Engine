use super::*;
pub(super) struct Layout {
    pub side: u32,
    pub charts: Vec<Chart>,
}
pub(super) struct Chart {
    pub start: usize,
    pub xy: [u32; 2],
    pub size: [u32; 2],
    pub uv: Vec<[Vec2; 3]>,
}
const PAD: u32 = 2;
fn pair(a: &Face, b: &Face) -> bool {
    if a.normal.dot(b.normal) < 0.99999 {
        return false;
    }
    for i in 0..3 {
        for j in 0..3 {
            if a.pts[i] == b.pts[(j + 1) % 3] && a.pts[(i + 1) % 3] == b.pts[j] {
                return true;
            }
        }
    }
    false
}
pub(super) fn layout(z: &Zone, m: &mut Model) -> Option<Layout> {
    let mut charts = Vec::new();
    let mut start = 0;
    let mut area = 0u64;
    while start < z.faces.len() {
        let f = &z.faces[start];
        let count =
            if z.targets.get(start + 1) == Some(&z.targets[start]) && pair(f, &z.faces[start + 1]) { 2 } else { 1 };
        let faces = &z.faces[start..start + count];
        let axis = (f.pts[1] - f.pts[0]).normalize();
        let up = f.normal.cross(axis);
        let mut uv: Vec<_> =
            faces.iter().map(|t| t.pts.map(|p| Vec2::new(axis.dot(p - f.pts[0]), up.dot(p - f.pts[0])))).collect();
        // Reuse authored chart coordinates only if they form a continuous, unfolded island.
        let signed = |[a, b, c]: [Vec2; 3]| (b - a).perp_dot(c - a);
        let det = signed(f.supplied);
        if det.abs() > 1e-8
            && faces.iter().all(|t| {
                signed(t.supplied) * det > 0.
                    && t.pts
                        .iter()
                        .enumerate()
                        .all(|(k, p)| f.pts.iter().position(|q| q == p).is_none_or(|j| f.supplied[j] == t.supplied[k]))
            })
        {
            let scale = (signed(uv[0]) / det).abs().sqrt();
            for (a, t) in uv.iter_mut().zip(faces) {
                *a = t.supplied.map(|p| p * scale)
            }
        }
        let min = uv.iter().flatten().copied().reduce(Vec2::min)?;
        for p in uv.iter_mut().flatten() {
            *p = (*p - min) * f.density + Vec2::splat(PAD as f32)
        }
        let max = uv.iter().flatten().copied().reduce(Vec2::max)?;
        if !max.is_finite() || max.max_element() > 4093. {
            return None;
        }
        let size = (max.ceil().as_uvec2() + PAD + 1).to_array();
        area += u64::from(size[0]) * u64::from(size[1]);
        charts.push(Chart { start, size, xy: [0; 2], uv });
        start += count;
    }
    let mut side = (area as f64).sqrt().ceil() as u32;
    let mut order: Vec<_> = (0..charts.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(charts[i].size[1]));
    loop {
        side = side.next_power_of_two();
        if side > 4096 {
            return None;
        }
        let (mut x, mut y, mut row) = (0, 0, 0);
        for &i in &order {
            let c = &mut charts[i];
            let [w, h] = c.size;
            if w > side {
                y = side + 1;
                break;
            }
            if x + w > side {
                x = 0;
                y += row;
                row = 0
            }
            c.xy = [x, y];
            x += w;
            row = row.max(h)
        }
        if y + row <= side {
            break;
        }
        side *= 2;
    }
    let mut at = 0;
    while at < z.targets.len() {
        let (mi, j) = z.targets[at];
        let p = &mut m.meshes[mi].prims[j];
        let n = p.indices.len();
        let expand = |a: &[[f32; 3]]| p.indices.iter().map(|&i| a[i as usize]).collect();
        p.positions = expand(&p.positions);
        p.normals = expand(&p.normals);
        if !p.uv0.is_empty() {
            p.uv0 = p.indices.iter().map(|&i| p.uv0[i as usize]).collect()
        }
        p.uv1 = vec![[0.; 2]; n];
        p.indices = (0..n as u32).collect();
        at += n / 3;
    }
    let mut base = 0;
    for c in &charts {
        for (k, uv) in c.uv.iter().enumerate() {
            let i = c.start + k;
            if i == 0 || z.targets[i] != z.targets[i - 1] {
                base = i
            }
            let (mi, j) = z.targets[i];
            let v = &mut m.meshes[mi].prims[j].uv1;
            for (a, t) in uv.iter().enumerate() {
                v[(i - base) * 3 + a] =
                    ((*t + Vec2::new(c.xy[0] as f32 + 0.5, c.xy[1] as f32 + 0.5)) / side as f32).to_array()
            }
        }
    }
    Some(Layout { side, charts })
}
impl Chart {
    // Closest point extends the island through its gutter without crossing a chart edge.
    pub fn sample(&self, x: u32, y: u32) -> (usize, Vec3, f32) {
        let p = Vec2::new(x as f32, y as f32);
        let mut best = (self.start, Vec3::X, f32::INFINITY);
        for (j, &[a, b, c]) in self.uv.iter().enumerate() {
            let det = (b - a).perp_dot(c - a);
            let v = (p - a).perp_dot(c - a) / det;
            let w = (b - a).perp_dot(p - a) / det;
            let bc = Vec3::new(1. - v - w, v, w);
            if bc.min_element() >= 0. {
                return (self.start + j, bc, 0.);
            }
            for (u, v, i, k) in [(a, b, Vec3::X, Vec3::Y), (b, c, Vec3::Y, Vec3::Z), (c, a, Vec3::Z, Vec3::X)] {
                let t = ((p - u).dot(v - u) / (v - u).length_squared()).clamp(0., 1.);
                let d = p.distance_squared(u.lerp(v, t));
                if d < best.2 {
                    best = (self.start + j, i.lerp(k, t), d)
                }
            }
        }
        best
    }
}
