//! Offline Voronoi fracture. See docs/ai/fracture.md.
mod clip;
mod physics;

use crate::{
    Report, geom,
    package::{BreakRec, MaterialRec, NONE, Package, PieceRec, crc32},
    source::{Model, Node},
};
use clip::{Corner, Face, Tri};
use glam::{DVec2, DVec3 as V, Mat3, Vec3};
use story_engine::{core::error, render::Vertex};

pub use crate::package::MAX_PIECE_TRIANGLES as MAX_TRIANGLES;

/// Local bits still present but unreachable from any remaining anchor.
pub fn unsupported(neighbours: &[u32], anchors: u32, broken: u32) -> u32 {
    let present = u32::MAX.checked_shr(32 - neighbours.len().min(32) as u32).unwrap_or(0) & !broken;
    let mut pending = anchors & present;
    let mut reached = pending;
    while pending != 0 {
        let i = pending.trailing_zeros() as usize;
        pending &= pending - 1;
        pending |= neighbours[i] & present & !reached;
        reached |= pending;
    }
    present & !reached
}

fn bounds(tris: &[Tri]) -> (V, V) {
    tris.iter().flat_map(Tri::points).fold((V::INFINITY, V::NEG_INFINITY), |(l, h), p| (l.min(p), h.max(p)))
}

fn source(model: &Model, node: &Node) -> Result<(Vec<Tri>, usize, Mat3), String> {
    let m = node.mesh.ok_or("missing mesh")?;
    if node.skin.is_some()
        || node.extras.get("trigger").is_some_and(|v| v.is_string() || crate::checks::boolean(v) == Some(true))
    {
        return Err("expected a rigid visible mesh".into());
    }
    let linear = Mat3::from_mat4(node.world);
    let x = linear.x_axis.normalize_or_zero();
    let z = x.cross(linear.y_axis).normalize_or_zero();
    let axes = Mat3::from_cols(x, z.cross(x), z);
    let transform = axes.transpose() * linear;
    let normal = transform.inverse().transpose();
    let mut tris = Vec::new();
    let mut unique = std::collections::BTreeSet::new();
    let mut used = 0;
    for prim in &model.meshes[m].prims {
        let generated;
        let normals = if prim.normals.is_empty() {
            generated = geom::smooth_normals(prim);
            &generated
        } else {
            &prim.normals
        };
        let mut seen = vec![false; prim.positions.len()];
        for t in prim.indices.as_chunks::<3>().0 {
            let v = t.map(|i| {
                let i = i as usize;
                let p = transform * Vec3::from(prim.positions[i]);
                if !std::mem::replace(&mut seen[i], true) {
                    used += 1;
                    unique.insert(p.to_array().map(|x| if x == 0. { 0 } else { x.to_bits() }));
                }
                let uv = |s: &[[f32; 2]]| DVec2::from(s.get(i).copied().unwrap_or_default().map(f64::from));
                Corner {
                    p: p.as_dvec3(),
                    n: (normal * Vec3::from(normals[i])).normalize_or(Vec3::Y).as_dvec3(),
                    uv: uv(&prim.uv0),
                    uv2: uv(&prim.uv1),
                }
            });
            tris.push(Tri { v, material: prim.material.map_or(NONE, |m| m as u32), other: None });
        }
    }
    clip::validate(&tris)?;
    if physics::volume(&tris) <= 0. {
        return Err("non-positive volume".into());
    }
    Ok((tris, used - unique.len(), axes))
}

// Intersect a line with the solid and sample inside a filled interval. Thin
// plates cost the same as cubes. Concavities can yield several intervals.
fn sample(tris: &[Tri], mut p: V, k: usize, r: f64) -> Option<V> {
    let mut hits = Vec::new();
    let axis = V::AXES[k];
    for t in tris {
        let [a, b, c] = t.points();
        let det = (b - a).cross(c - a).dot(axis);
        if det == 0. {
            continue;
        }
        let u = (p - a).cross(c - a).dot(axis) / det;
        let v = (b - a).cross(p - a).dot(axis) / det;
        if u >= 0. && v >= 0. && u + v <= 1. {
            hits.push(a[k] + u * (b[k] - a[k]) + v * (c[k] - a[k]))
        }
    }
    hits.sort_by(f64::total_cmp);
    if !hits.len().is_multiple_of(2) {
        return None;
    }
    let mut d = r * hits.as_chunks::<2>().0.iter().map(|w| w[1] - w[0]).sum::<f64>();
    for w in hits.as_chunks::<2>().0 {
        if d < w[1] - w[0] {
            p[k] = w[0] + d;
            return Some(p);
        }
        d -= w[1] - w[0];
    }
    None
}

fn sites(tris: &[Tri], count: usize, kind: u32, grain: Option<usize>, mut seed: u32) -> Result<(Vec<V>, V), String> {
    let (lo, hi) = bounds(tris);
    let size = hi - lo;
    let mid = (hi + lo) * 0.5;
    let mut axes = [0, 1, 2];
    axes.sort_by(|&i, &j| size[j].total_cmp(&size[i]));
    let [x, y, z] = axes;
    let mut metric = V::ONE;
    if kind == 2 {
        let g = grain.unwrap_or(x);
        metric[g] = (size.min_element() / size[g] * 0.12).powi(2)
    }
    let mut rand = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (f64::from(seed) + 0.5) / 4294967296.
    };
    let mut sites = Vec::<V>::new();
    if kind == 1 {
        let rings = count.div_ceil(9);
        let phase = rand() * std::f64::consts::TAU;
        for ring in 0..rings {
            let n = count / rings + usize::from(ring < count % rings);
            for i in 0..n {
                let angle = phase + (i as f64 + 0.16 * rand()) * std::f64::consts::TAU / n as f64;
                let radius = (ring as f64 + 0.35 + 0.12 * rand()) / rings as f64;
                let mut p = mid;
                p[x] += angle.cos() * size[x] * 0.48 * radius;
                p[y] += angle.sin() * size[y] * 0.48 * radius;
                if let Some(q) = sample(tris, p, z, 0.5) {
                    sites.push(q)
                }
            }
        }
    }
    // Best candidate sampling spreads sites while preserving the name-seeded jitter.
    let mut candidates = Vec::new();
    for i in 0..4096 {
        if sites.len() == count || candidates.len() >= count * 12 {
            break;
        }
        let mut p = lo + size * V::new(rand(), rand(), rand());
        if i >= count * 24 {
            let [a, b, c] = tris[i % tris.len()].points();
            p = a.lerp(b, rand()).lerp(c, rand());
        }
        if let Some(q) = sample(tris, p, z, 0.04 + 0.92 * rand()) {
            candidates.push(q)
        }
    }
    while sites.len() < count {
        let score = |p: V| {
            let d = sites.iter().map(|&s| ((p - s) * (p - s)).dot(metric)).fold(f64::INFINITY, f64::min);
            if kind == 5 { d / (0.06 + ((p - mid) / size).length_squared()) } else { d }
        };
        let i = candidates
            .iter()
            .enumerate()
            .max_by(|a, b| score(*a.1).total_cmp(&score(*b.1)))
            .ok_or("too few interior samples")?
            .0;
        sites.push(candidates.swap_remove(i));
    }
    Ok((sites, metric))
}

fn cells(tris: &[Tri], sites: &[V], metric: V, inside: u32) -> Result<Vec<Vec<Tri>>, String> {
    let mut result = Vec::new();
    for (i, &p) in sites.iter().enumerate() {
        let mut faces: Vec<_> =
            tris.iter().map(|t| Face { corners: t.v.to_vec(), material: t.material, other: None }).collect();
        let mut order: Vec<_> = (0..sites.len()).filter(|&j| j != i).collect();
        let dist = |j: usize| ((sites[j] - p) * (sites[j] - p)).dot(metric);
        order.sort_by(|&a, &b| dist(a).total_cmp(&dist(b)));
        for j in order {
            let q = sites[j];
            let n = ((q - p) * metric).try_normalize().ok_or("coincident sites")?;
            clip::cut(&mut faces, (p + q) * 0.5, n, j, inside)?;
        }
        result.push(clip::finish(faces)?);
    }
    let ratio = result.iter().map(|t| physics::volume(t)).sum::<f64>() / physics::volume(tris);
    if !ratio.is_finite() || (ratio - 1.).abs() > 0.0001 {
        return Err(format!("volume ratio {ratio}"));
    }
    Ok(result)
}

fn anchor(model: &Model, node: &Node, axes: Mat3, tris: &[Tri]) -> Result<Option<(V, V)>, String> {
    let Some(value) = node.extras.get("break_anchor") else { return Ok(None) };
    if let Some(name) = value.as_str() {
        let a = model.nodes.iter().find(|a| a.name == name).ok_or_else(|| format!("unknown anchor {name}"))?;
        let (l, h) = geom::bounds(model, a.mesh);
        let mut lo = V::INFINITY;
        let mut hi = V::NEG_INFINITY;
        for i in 0..8 {
            let p = Vec3::from_array(std::array::from_fn(|k| if i & (1 << k) == 0 { l[k] } else { h[k] }));
            let q = (axes.transpose() * (a.world.transform_point3(p) - node.world.w_axis.truncate())).as_dvec3();
            lo = lo.min(q);
            hi = hi.max(q);
        }
        return Ok(Some((lo, hi)));
    }
    if crate::checks::boolean(value) == Some(true) {
        let (l, mut h) = bounds(tris);
        h.y = l.y;
        return Ok(Some((l, h)));
    }
    Ok(None)
}
fn touches(t: &Tri, (lo, hi): (V, V)) -> bool {
    let mid = (lo + hi) * 0.5;
    let half = (hi - lo) * 0.5;
    let [a, b, c] = t.points().map(|p| p - mid);
    let overlap = |axis: V| {
        let r = half.dot(axis.abs()) + 1e-7 * axis.length();
        let [x, y, z] = [a, b, c].map(|v| axis.dot(v));
        x.min(y).min(z) <= r && x.max(y).max(z) >= -r
    };
    overlap(t.normal())
        && V::AXES.iter().all(|&u| overlap(u) && [b - a, c - b, a - c].iter().all(|&e| overlap(u.cross(e))))
}

fn bake(model: &Model, b: &mut BreakRec, out: &mut Package, report: &mut Report) -> Result<(), String> {
    let node = &model.nodes[b.node as usize];
    let (tris, welded, axes) = source(model, node)?;
    let anchor = anchor(model, node, axes, &tris)?;
    let kind = b.material as usize;
    if b.pieces == 0 {
        b.pieces = [24, 24, 12, 24, 24, 16][kind]
    }
    let density = [2400., 2500., 650., 2400., 1800., 2300.][kind];
    let color = [
        [0.42, 0.41, 0.38],
        [0.48, 0.88, 0.94],
        [0.67, 0.38, 0.16],
        [0.42, 0.41, 0.38],
        [0.56, 0.19, 0.09],
        [0.87, 0.8, 0.68],
    ][kind];
    let name = out.intern(&format!("{}:inside", node.name));
    b.inside = out.materials.len() as u32;
    // Pieces of something see-through are see-through at the cut too, and look like the rest.
    let glass = node.mesh.and_then(|m| {
        let used = model.meshes[m].prims.iter().filter_map(|p| p.material);
        used.map(|m| &model.materials[m]).find(|m| m.blend)
    });
    let solid = MaterialRec {
        name,
        base: NONE,
        normal: NONE,
        emissive_map: NONE,
        base_color: [color[0], color[1], color[2], 1.],
        roughness: 0.8,
        ..Default::default()
    };
    out.materials.push(glass.map_or(solid, |m| MaterialRec {
        // A little brighter and denser than the pane, so standing edges read against a pale floor.
        base_color: std::array::from_fn(|k| {
            (m.base_color[k] * if k < 3 { 1.1 } else { 2.0 }).min(if k < 3 { 1.0 } else { 0.7 })
        }),
        metallic: m.metallic,
        roughness: m.roughness,
        flags: 8,
        ..solid
    }));
    let grain = node
        .extras
        .get("break_grain")
        .and_then(|v| v.as_str())
        .and_then(|v| ["x", "y", "z"].iter().position(|&s| s == v));
    let mut result = Err("no sites".to_string());
    for attempt in 0..4 {
        let (sites, metric) =
            sites(&tris, b.pieces as usize, b.material, grain, crc32(node.name.as_bytes()).wrapping_add(attempt))?;
        result = cells(&tris, &sites, metric, b.inside);
        if result.is_ok() {
            break;
        }
    }
    let cells = result?;
    let count = cells.iter().map(Vec::len).sum::<usize>();
    report.stats.fractures.push((node.name.clone(), cells.len(), count, welded, 0.));
    if !budget(report, &node.name, count) {
        return Ok(());
    }
    b.first_piece = out.pieces.len() as u32;
    b.anchor = 0;
    let mut area = [[0.; 32]; 32];
    for (i, cell) in cells.iter().enumerate() {
        let (mut p, h) = physics::properties(cell, density)?;
        if let Some(stat) = report.stats.fractures.last_mut() {
            stat.4 = stat.4.max(p.hull_error)
        }
        p.first_hull = out.hulls.len() as u32;
        out.hulls.extend(h);
        p.first_mesh = out.meshes.len() as u32;
        let mut groups = std::collections::BTreeMap::<_, Vec<_>>::new();
        for t in cell {
            if let Some(j) = t.other {
                area[i][j] += t.normal().length() * 0.5
            }
            if anchor.is_some_and(|a| touches(t, a)) {
                b.anchor |= 1 << i
            }
            groups.entry(t.material).or_default().extend(t.v);
        }
        for (material, vertices) in groups {
            let vertices = vertices.into_iter().map(|v| {
                Vertex::new(v.p.as_vec3(), v.n.as_vec3().normalize_or(Vec3::Y), v.uv.as_vec2(), v.uv2.as_vec2())
            });
            geom::piece_mesh(vertices, &format!("{}:{i}", node.name), material, out, report);
        }
        p.mesh_count = out.meshes.len() as u32 - p.first_mesh;
        out.pieces.push(p);
    }
    let pieces = &mut out.pieces[b.first_piece as usize..];
    for (i, p) in pieces.iter_mut().enumerate() {
        for j in 0..cells.len() {
            if area[i][j].min(area[j][i]) > 1e-6 {
                p.neighbours |= 1 << j
            }
        }
    }
    Ok(())
}
pub(crate) fn build(model: &Model, out: &mut Package, report: &mut Report) {
    for i in 0..out.breakables.len() {
        let mut b = out.breakables[i];
        if let Err(reason) = bake(model, &mut b, out, report) {
            report.error(
                error::FRACTURE_INVALID,
                &model.nodes[b.node as usize].name,
                reason,
                "closed outward-facing solid",
            );
        }
        out.breakables[i] = b;
    }
    report.stats.meshes = out.meshes.len();
}

fn budget(report: &mut Report, name: &str, count: usize) -> bool {
    if count <= MAX_TRIANGLES {
        return true;
    }
    report.error(error::FRACTURE_BUDGET, name, format!("{count} triangles"), MAX_TRIANGLES.to_string());
    false
}

#[test]
fn total_triangle_budget() {
    let mut report = Report::default();
    assert!(budget(&mut report, "crate", MAX_TRIANGLES));
    assert!(!budget(&mut report, "crate", MAX_TRIANGLES + 1));
    assert_eq!(report.errors[0].info.code, "E0801");
}
