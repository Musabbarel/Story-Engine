use super::*;
use glam::DMat3;
use std::collections::BTreeSet;

pub(super) fn volume(tris: &[Tri]) -> f64 {
    let o = tris.first().map_or(V::ZERO, |t| t.v[0].p);
    tris.iter()
        .map(|t| {
            let [a, b, c] = t.points().map(|p| p - o);
            a.dot(b.cross(c)) / 6.
        })
        .sum()
}

// Grow an oriented tetrahedron towards the most distant support point. If the
// vertex budget runs out, expand about an interior point to enclose the mesh.
fn hull(points: &[V]) -> Result<(Vec<V>, f64), String> {
    let far = |score: &dyn Fn(V) -> f64| {
        points.iter().copied().max_by(|&a, &b| score(a).total_cmp(&score(b))).ok_or("empty hull")
    };
    let a = far(&|p| p.x)?;
    let b = far(&|p| p.distance_squared(a))?;
    let c = far(&|p| (b - a).cross(p - a).length_squared())?;
    let d = far(&|p| (b - a).cross(c - a).dot(p - a).abs())?;
    let o = (a + b + c + d) * 0.25;
    let mut vertices = vec![a, b, c, d];
    let mut faces = vec![[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]];
    let plane = |v: &[V], f: [usize; 3]| {
        let [a, b, c] = f.map(|i| v[i]);
        let n = (b - a).cross(c - a).normalize_or_zero();
        (n, (a - o).dot(n))
    };
    for f in &mut faces {
        if plane(&vertices, *f).1 < 0. {
            f.swap(0, 1)
        }
    }
    loop {
        let mut ratio = 1.;
        let mut best = None;
        let mut vol = 0.;
        for &f in &faces {
            let (n, h) = plane(&vertices, f);
            if h <= 0. {
                return Err("degenerate hull".into());
            }
            let [x, y, z] = f.map(|i| vertices[i] - o);
            vol += x.dot(y.cross(z)) / 6.;
            let p = far(&|p| (p - o).dot(n))?;
            let r = (p - o).dot(n) / h;
            if r > ratio {
                ratio = r;
                best = Some(p)
            }
        }
        if vertices.len() == 32 || ratio < 1.0000001 {
            let ids: BTreeSet<_> = faces.iter().flatten().copied().collect();
            return Ok((ids.into_iter().map(|i| o + (vertices[i] - o) * ratio).collect(), vol * ratio.powi(3)));
        }
        let p = best.ok_or("missing hull support")?;
        let mut rim = BTreeSet::new();
        faces.retain(|&f| {
            let (n, h) = plane(&vertices, f);
            if (p - o).dot(n) <= h + 1e-12 * h {
                return true;
            }
            for i in 0..3 {
                let (a, b) = (f[i], f[(i + 1) % 3]);
                if !rim.remove(&(b, a)) {
                    rim.insert((a, b));
                }
            }
            false
        });
        faces.extend(rim.into_iter().map(|(a, b)| [a, b, vertices.len()]));
        vertices.push(p);
    }
}

pub(super) fn properties(tris: &[Tri], density: f64) -> Result<(PieceRec, Vec<[f32; 3]>), String> {
    let vol = volume(tris);
    if vol <= 0. || !vol.is_finite() {
        return Err("empty or inverted cell".into());
    }
    let points: Vec<_> = tris.iter().flat_map(Tri::points).collect();
    let o = points[0];
    let mut center = V::ZERO;
    for t in tris {
        let [a, b, c] = t.points().map(|p| p - o);
        center += (a + b + c) * a.dot(b.cross(c)) / (24. * vol);
    }
    center += o;
    // Integral of r r^T over each signed tetrahedron about the centre of mass.
    let mut q = DMat3::ZERO;
    for t in tris {
        let [a, b, c] = t.points().map(|p| p - center);
        let w = a.dot(b.cross(c)) * density / 120.;
        for v in [a, b, c, a + b + c] {
            q += DMat3::from_cols(v * v.x, v * v.y, v * v.z) * w
        }
    }
    let inertia = DMat3::IDENTITY * (q.x_axis.x + q.y_axis.y + q.z_axis.z) - q;
    let radius = points.iter().map(|p| p.distance(center)).fold(0., f64::max) as f32;
    let (h, hvol) = hull(&points)?;
    let rec = PieceRec {
        center: center.as_vec3().to_array(),
        volume: vol as f32,
        mass: (vol * density) as f32,
        inertia: inertia.as_mat3().to_cols_array(),
        radius,
        particle_only: u32::from(radius < 0.03),
        hull_error: ((hvol / vol) - 1.).abs() as f32,
        hull_count: h.len() as u32,
        ..Default::default()
    };
    let h: Vec<_> = h.iter().map(|p| p.as_vec3().to_array()).collect();
    if !rec.valid_physics() || h.iter().flatten().any(|x| !x.is_finite()) {
        return Err("physics outside f32 range".into());
    }
    Ok((rec, h))
}
