//! Vertex conversion, merging, deduplication, vertex cache ordering and the scene records.

use std::collections::{BTreeMap, HashMap};

use glam::{Mat3, Mat4, Vec2, Vec3};
use serde_json::Value;
use story_engine::core::error;
use story_engine::render::Vertex;

use crate::Report;
use crate::checks::{self, BREAK_MATERIALS, Props};
use crate::package::{
    BreakRec, ChannelRec, ColliderRec, InstanceRec, JointRec, MeshRec, NONE, NodeRec, Package, VolumeRec,
};
use crate::source::{Model, Prim};

const CACHE: usize = 32;

/// Misses per triangle of a 16-entry FIFO cache.
pub fn acmr(indices: &[u32]) -> f64 {
    let mut fifo = [u32::MAX; 16];
    let (mut at, mut misses) = (0, 0u32);
    for &i in indices {
        if !fifo.contains(&i) {
            fifo[at] = i;
            at = (at + 1) % fifo.len();
            misses += 1;
        }
    }
    f64::from(misses) * 3.0 / indices.len().max(1) as f64
}

/// Tom Forsyth's linear-speed vertex cache ordering.
pub fn optimize_cache(indices: &[u32], vertex_count: usize) -> Vec<u32> {
    let triangles = indices.len() / 3;
    let mut left = vec![0u32; vertex_count];
    indices.iter().for_each(|&i| left[i as usize] += 1);
    let mut first = vec![0usize; vertex_count + 1];
    for v in 0..vertex_count {
        first[v + 1] = first[v] + left[v] as usize;
    }
    let mut fill = first.clone();
    let mut of_vertex = vec![0u32; indices.len()];
    for (i, &v) in indices.iter().enumerate() {
        of_vertex[fill[v as usize]] = (i / 3) as u32;
        fill[v as usize] += 1;
    }
    let score = |position: Option<usize>, left: u32| -> f32 {
        if left == 0 {
            return -1.0;
        }
        let cache = match position {
            Some(p) if p < 3 => 0.75,
            Some(p) if p < CACHE => (1.0 - (p - 3) as f32 / (CACHE - 3) as f32).powf(1.5),
            _ => 0.0,
        };
        cache + 2.0 / (left as f32).sqrt()
    };
    let mut scores: Vec<f32> = left.iter().map(|&l| score(None, l)).collect();
    let mut done = vec![false; triangles];
    let mut out = Vec::with_capacity(indices.len());
    let mut cache: Vec<u32> = Vec::with_capacity(CACHE + 3);
    let (mut cursor, mut best) = (0, None);
    while out.len() < indices.len() {
        let t = best.unwrap_or_else(|| {
            while done[cursor] {
                cursor += 1;
            }
            cursor
        });
        done[t] = true;
        let tri = &indices[t * 3..t * 3 + 3];
        out.extend_from_slice(tri);
        for &v in tri {
            left[v as usize] -= 1;
            cache.retain(|&c| c != v);
        }
        cache.splice(0..0, tri.iter().copied());
        for (position, &v) in cache.iter().enumerate() {
            scores[v as usize] = score((position < CACHE).then_some(position), left[v as usize]);
        }
        cache.truncate(CACHE);
        best = None;
        let mut top = 0.0;
        for &v in &cache {
            for &n in &of_vertex[first[v as usize]..first[v as usize + 1]] {
                let n = n as usize;
                if !done[n] {
                    let s: f32 = indices[n * 3..n * 3 + 3].iter().map(|&i| scores[i as usize]).sum();
                    if s > top {
                        (top, best) = (s, Some(n));
                    }
                }
            }
        }
    }
    out
}

/// Vertices being collected for one mesh record.
#[derive(Default)]
struct Builder {
    /// 24 vertex bytes plus 8 skin bytes.
    vertices: Vec<[u8; 32]>,
    lookup: HashMap<[u8; 32], u32>,
    indices: Vec<u32>,
}

fn vertex_bytes(v: &Vertex, skin: [u8; 8]) -> [u8; 32] {
    let mut b = [0; 32];
    for k in 0..3 {
        b[k * 4..k * 4 + 4].copy_from_slice(&v.pos[k].to_le_bytes());
        b[12 + k] = v.normal[k] as u8;
    }
    for k in 0..2 {
        b[16 + k * 2..18 + k * 2].copy_from_slice(&v.uv[k].to_le_bytes());
        b[20 + k * 2..22 + k * 2].copy_from_slice(&v.uv2[k].to_le_bytes());
    }
    b[24..].copy_from_slice(&skin);
    b
}

/// Decode one finite binary16 UV component.
pub fn half(bits: u16) -> f32 {
    let (sign, exp, mant) =
        (if bits & 0x8000 == 0 { 1.0 } else { -1.0 }, i32::from(bits >> 10 & 31), f32::from(bits & 1023));
    sign * if exp == 0 { mant * 2f32.powi(-24) } else { (1.0 + mant / 1024.0) * 2f32.powi(exp - 15) }
}

/// Joint ids and weights scaled to sum 255.
fn skin_bytes(joints: [u16; 4], weights: [f32; 4]) -> Option<[u8; 8]> {
    let sum: f32 = weights.iter().sum();
    if !(sum.is_finite() && sum > 0.0) || weights.iter().any(|&w| w < 0.0) || joints.iter().any(|&j| j > 255) {
        return None;
    }
    let mut out = [0u8; 8];
    let mut total = 0i32;
    for k in 0..4 {
        out[k] = if weights[k] > 0.0 { joints[k] as u8 } else { 0 };
        out[4 + k] = (weights[k] / sum * 255.0).round() as u8;
        total += i32::from(out[4 + k]);
    }
    let big = (0..4).max_by(|&a, &b| weights[a].total_cmp(&weights[b])).unwrap_or(0);
    out[4 + big] = (i32::from(out[4 + big]) + 255 - total) as u8;
    Some(out)
}

/// Normals from the triangles, area weighted, for files without them.
pub(crate) fn smooth_normals(p: &Prim) -> Vec<[f32; 3]> {
    let mut sum = vec![Vec3::ZERO; p.positions.len()];
    for t in p.indices.as_chunks::<3>().0 {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(p.positions[i as usize]));
        let n = (b - a).cross(c - a);
        t.iter().for_each(|&i| sum[i as usize] += n);
    }
    sum.into_iter().map(|n| n.normalize_or(Vec3::Y).to_array()).collect()
}

/// Converts and appends one primitive, moved by `world`. `skin_joints`: joint count when skinned.
fn append(b: &mut Builder, p: &Prim, world: Mat4, skin_joints: Option<usize>, object: &str, report: &mut Report) {
    let normal_matrix = Mat3::from_mat4(world).inverse().transpose();
    let generated;
    let normals = if p.normals.is_empty() {
        generated = smooth_normals(p);
        &generated
    } else {
        &p.normals
    };
    let base: Vec<u32> = (0..p.positions.len())
        .map(|i| {
            let normal = (normal_matrix * Vec3::from(normals[i])).normalize_or(Vec3::Y);
            let uv = p.uv0.get(i).map_or(Vec2::ZERO, |&u| u.into());
            let uv2 = p.uv1.get(i).map_or(Vec2::ZERO, |&u| u.into());
            let v = Vertex::new(world.transform_point3(p.positions[i].into()), normal, uv, uv2);
            let skin = match skin_joints {
                Some(count) => p
                    .joints
                    .get(i)
                    .zip(p.weights.get(i))
                    .filter(|(j, w)| (0..4).all(|k| w[k] <= 0.0 || usize::from(j[k]) < count))
                    .and_then(|(&j, &w)| skin_bytes(j, w))
                    .unwrap_or_else(|| {
                        report.error(
                            error::GEOMETRY_INVALID,
                            object,
                            format!("vertex {i} has bad joints or weights"),
                            "4 joints of the skin, weights >= 0, sum > 0",
                        );
                        [0, 0, 0, 0, 255, 0, 0, 0]
                    }),
                None => [0; 8],
            };
            let s = &mut report.stats;
            s.vertices_in += 1;
            let stored =
                Vec3::from(std::array::from_fn::<f32, 3, _>(|k| f32::from(v.normal[k]) / 127.0)).normalize_or(Vec3::Y);
            s.max_normal_error_deg = s.max_normal_error_deg.max(stored.angle_between(normal).to_degrees());
            s.max_uv_error = s.max_uv_error.max((uv - Vec2::new(half(v.uv[0]), half(v.uv[1]))).abs().max_element());
            let back = Vec2::new(f32::from(v.uv2[0]), f32::from(v.uv2[1])) / 65535.0;
            if uv2.min_element() < -0.001 || uv2.max_element() > 1.001 || uv.abs().max_element() > 2048.0 {
                report.error(
                    error::GEOMETRY_INVALID,
                    object,
                    format!("uv {uv} uv2 {uv2} at vertex {i}"),
                    "uv within 2048, lightmap uv2 within 0..1",
                );
            } else {
                s.max_uv2_error = s.max_uv2_error.max((uv2 - back).abs().max_element());
            }
            let bytes = vertex_bytes(&v, skin);
            *b.lookup.entry(bytes).or_insert_with(|| {
                b.vertices.push(bytes);
                b.vertices.len() as u32 - 1
            })
        })
        .collect();
    // A mirrored transform turns triangles inside out.
    let flip = world.determinant() < 0.0;
    for t in p.indices.as_chunks::<3>().0 {
        let [x, y, z] = [t[0], t[1], t[2]].map(|i| base[i as usize]);
        b.indices.extend(if flip { [x, z, y] } else { [x, y, z] });
    }
}

/// Orders the collected triangles and writes one mesh record.
fn finish(mut b: Builder, name: &str, material: u32, skin: u32, out: &mut Package, report: &mut Report) -> u32 {
    let before = acmr(&b.indices);
    let ordered = optimize_cache(&b.indices, b.vertices.len());
    let weight = (ordered.len() / 3) as f64;
    let total = (out.indices.len() / 12) as f64 + weight;
    let s = &mut report.stats;
    let mix = |old: f64, new: f64| old + (new - old) * weight / total.max(1.0);
    s.acmr_before = mix(s.acmr_before, before);
    s.acmr_after = mix(s.acmr_after, acmr(&ordered));
    // Vertices in order of first use.
    let mut remap = vec![NONE; b.vertices.len()];
    let mut vertices = Vec::with_capacity(b.vertices.len());
    b.indices = ordered
        .iter()
        .map(|&i| {
            if remap[i as usize] == NONE {
                remap[i as usize] = vertices.len() as u32;
                vertices.push(b.vertices[i as usize]);
            }
            remap[i as usize]
        })
        .collect();
    let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    let first_vertex = (out.vertices.len() / 24) as u32;
    let first_skin = if skin == NONE { NONE } else { (out.skin_vertices.len() / 8) as u32 };
    for v in &vertices {
        let p = Vec3::from(std::array::from_fn::<f32, 3, _>(|k| {
            f32::from_le_bytes([v[k * 4], v[k * 4 + 1], v[k * 4 + 2], v[k * 4 + 3]])
        }));
        (min, max) = (min.min(p), max.max(p));
        out.vertices.extend_from_slice(&v[..24]);
        if skin != NONE {
            out.skin_vertices.extend_from_slice(&v[24..]);
        }
    }
    s.vertices_out += vertices.len();
    let name = out.intern(name);
    out.meshes.push(MeshRec {
        name,
        first_vertex,
        vertex_count: vertices.len() as u32,
        first_index: (out.indices.len() / 4) as u32,
        index_count: b.indices.len() as u32,
        material,
        skin,
        first_skin,
        min: min.to_array(),
        max: max.to_array(),
    });
    b.indices.iter().for_each(|i| out.indices.extend(i.to_le_bytes()));
    out.meshes.len() as u32 - 1
}

pub(crate) fn bounds(model: &Model, mesh: Option<usize>) -> (Vec3, Vec3) {
    let points = mesh.into_iter().flat_map(|m| model.meshes[m].prims.iter().flat_map(|p| p.positions.iter().copied()));
    let (min, max) = points.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), p| (a.min(p.into()), b.max(p.into())));
    // An object without a mesh is Blender's cube empty: 2 m before scaling.
    if min.x > max.x { (Vec3::splat(-1.0), Vec3::splat(1.0)) } else { (min, max) }
}

fn collider(model: &Model, node: usize, kind: usize, out: &mut Package, report: &mut Report) {
    let n = &model.nodes[node];
    let (min, max) = bounds(model, n.mesh);
    let (center, half) = ((min + max) * 0.5, (max - min) * 0.5);
    let size = match kind {
        0 => half,
        1 => Vec3::splat(half.max_element()),
        2 => Vec3::new(half.x.max(half.z), half.y.max(half.x.max(half.z)), 0.0),
        _ => Vec3::ZERO,
    };
    let (first_point, first_index) = (out.points.len() as u32, out.collider_indices.len() as u32);
    if kind >= 3 {
        let mut seen: HashMap<[u32; 3], u32> = HashMap::new();
        for p in n.mesh.iter().flat_map(|&m| &model.meshes[m].prims) {
            let ids: Vec<u32> = p
                .positions
                .iter()
                .map(|v| {
                    *seen.entry(v.map(f32::to_bits)).or_insert_with(|| {
                        out.points.push(*v);
                        out.points.len() as u32 - 1 - first_point
                    })
                })
                .collect();
            if kind == 4 {
                out.collider_indices.extend(p.indices.iter().map(|&i| ids[i as usize]));
            }
        }
        let count = out.points.len() - first_point as usize;
        if count < 4 && kind == 3 || kind == 3 && count > 32 || count == 0 {
            report.error(
                error::GEOMETRY_INVALID,
                &n.name,
                format!("{count} collision points"),
                "hull: a mesh with 4..=32 distinct points; mesh: any mesh",
            );
        }
    }
    out.colliders.push(ColliderRec {
        node: node as u32,
        kind: kind as u32,
        transform: n.world.to_cols_array(),
        center: center.to_array(),
        size: size.to_array(),
        first_point,
        point_count: out.points.len() as u32 - first_point,
        first_index,
        index_count: out.collider_indices.len() as u32 - first_index,
    });
}

/// Fills everything except textures. Material ids match `model.materials`.
pub fn build(model: &Model, out: &mut Package, report: &mut Report) {
    let props = checks::props(&model.nodes);
    for (n, _) in model.nodes.iter().zip(&props) {
        let name = out.intern(&n.name);
        out.nodes.push(NodeRec { name, parent: n.parent.map_or(NONE, |p| p as u32), t: n.t, r: n.r, s: n.s });
    }
    for (skin, s) in model.skins.iter().enumerate() {
        out.joints.extend(s.joints.iter().map(|j| JointRec { skin: skin as u32, node: j.0 as u32, inverse_bind: j.1 }));
    }

    // A node moves if it or an ancestor is animated.
    let mut moves = vec![false; model.nodes.len()];
    model.clips.iter().flat_map(|c| &c.channels).for_each(|c| moves[c.node] = true);
    for i in 0..model.nodes.len() {
        moves[i] |= model.nodes[i].parent.is_some_and(|p| moves[p]);
    }
    let mut uses = vec![0; model.meshes.len()];
    let drawn = |i: usize, p: &Props| model.nodes[i].mesh.filter(|_| p.trigger.is_none());
    for (i, p) in props.iter().enumerate() {
        if let Some(m) = drawn(i, p) {
            uses[m] += 1;
        }
    }

    // (zone, material) -> geometry of static, single-use meshes, in world space.
    let mut merged: BTreeMap<(String, u32), (Builder, u32)> = BTreeMap::new();
    let mut built: HashMap<(usize, Option<usize>), Vec<u32>> = HashMap::new();
    for (i, (n, p)) in model.nodes.iter().zip(&props).enumerate() {
        let zone = p.zone.clone().unwrap_or_else(|| "main".into());
        let Some(m) = drawn(i, p) else { continue };
        let mesh = &model.meshes[m];
        let material = |prim: &Prim| prim.material.map_or(NONE, |x| x as u32);
        let joints = n.skin.and_then(|s| model.skins.get(s)).map(|s| s.joints.len());
        if p.light_static && !p.breakable && !moves[i] && joints.is_none() && uses[m] == 1 {
            for prim in &mesh.prims {
                let slot =
                    merged.entry((zone.clone(), material(prim))).or_insert_with(|| (Builder::default(), i as u32));
                append(&mut slot.0, prim, n.world, None, &n.name, report);
            }
            continue;
        }
        if n.world.determinant() <= 0.0 && joints.is_none() {
            report.error(
                error::GEOMETRY_INVALID,
                &n.name,
                "negative or zero scale",
                "positive scale; apply scale in the modelling tool",
            );
        }
        // Instances of one mesh share one copy of the geometry.
        let ids = match built.get(&(m, n.skin)) {
            Some(ids) => ids.clone(),
            None => {
                let ids: Vec<u32> = mesh
                    .prims
                    .iter()
                    .map(|prim| {
                        let mut b = Builder::default();
                        append(&mut b, prim, Mat4::IDENTITY, joints, &n.name, report);
                        finish(b, &mesh.name, material(prim), n.skin.map_or(NONE, |s| s as u32), out, report)
                    })
                    .collect();
                built.insert((m, n.skin), ids.clone());
                ids
            }
        };
        // A skinned mesh is placed by its joints, not by its node.
        let transform = if joints.is_some() { Mat4::IDENTITY } else { n.world };
        for mesh in ids {
            let zone = out.intern(&zone);
            out.instances.push(InstanceRec {
                node: i as u32,
                mesh,
                zone,
                flags: u32::from(p.light_static),
                transform: transform.to_cols_array(),
            });
        }
    }
    for ((zone, material), (b, node)) in merged {
        let mesh = finish(b, &format!("merged:{zone}"), material, NONE, out, report);
        let zone = out.intern(&zone);
        out.instances.push(InstanceRec { node, mesh, zone, flags: 3, transform: Mat4::IDENTITY.to_cols_array() });
    }
    report.stats.meshes = out.meshes.len();
    report.stats.instances = out.instances.len();

    for (i, (n, p)) in model.nodes.iter().zip(&props).enumerate() {
        if let Some(kind) = p.collider {
            collider(model, i, kind, out, report);
        }
        if let Some(name) = &p.trigger {
            let (min, max) = bounds(model, n.mesh);
            let corners = (0..8).map(|c| {
                n.world.transform_point3(Vec3::select(glam::BVec3::new(c & 1 != 0, c & 2 != 0, c & 4 != 0), max, min))
            });
            let (min, max) = corners.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
            let name = out.intern(name);
            out.volumes.push(VolumeRec { name, node: i as u32, kind: 0, min: min.to_array(), max: max.to_array() });
        }
        if let Some(name) = &p.spawn {
            let at = n.world.w_axis.truncate().to_array();
            let name = out.intern(name);
            out.volumes.push(VolumeRec { name, node: i as u32, kind: 1, min: at, max: at });
        }
        if p.breakable {
            let e = &n.extras;
            let material = e
                .get("break_material")
                .and_then(Value::as_str)
                .and_then(|m| BREAK_MATERIALS.iter().position(|x| *x == m));
            let event = e.get("break_event").and_then(Value::as_str).map_or(NONE, |s| out.intern(s));
            out.breakables.push(BreakRec {
                node: i as u32,
                material: material.map_or(0, |m| m as u32 + 1),
                threshold: e.get("break_threshold").and_then(Value::as_f64).map_or(-1.0, |t| t as f32),
                pieces: e.get("break_pieces").and_then(Value::as_u64).unwrap_or(0).min(32) as u32,
                anchor: u32::from(
                    e.get("break_anchor").is_some_and(|v| v.is_string() || checks::boolean(v) == Some(true)),
                ),
                event,
                first_piece: 0,
                inside: NONE,
            });
        }
    }

    let mut clip = 0;
    for c in &model.clips {
        if c.channels.is_empty() {
            continue;
        }
        let clip_name = out.intern(&c.name);
        for ch in &c.channels {
            let first_time = out.anim.len() as u32;
            out.anim.extend(&ch.times);
            let first_value = out.anim.len() as u32;
            out.anim.extend(&ch.values);
            out.channels.push(ChannelRec {
                clip,
                clip_name,
                node: ch.node as u32,
                path: ch.path,
                step: u32::from(ch.step),
                first_time,
                count: ch.times.len() as u32,
                first_value,
            });
        }
        clip += 1;
    }
}

pub(crate) fn piece_mesh(
    vertices: impl Iterator<Item = Vertex>,
    name: &str,
    material: u32,
    out: &mut Package,
    report: &mut Report,
) {
    let mut b = Builder::default();
    for v in vertices {
        let bytes = vertex_bytes(&v, [0; 8]);
        let id = *b.lookup.entry(bytes).or_insert_with(|| {
            b.vertices.push(bytes);
            b.vertices.len() as u32 - 1
        });
        b.indices.push(id);
    }
    finish(b, name, material, NONE, out, report);
}
