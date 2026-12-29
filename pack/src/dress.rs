//! Expand authoring properties before collision, light charts and instance grouping.
use crate::{
    Report,
    checks::*,
    geom,
    source::*,
    tex::{self, Pixels},
};
use angine_engine::core::error::{DISPLACE_INVALID, DRESS_BUDGET, SCATTER_INVALID};
use glam::{Mat4, Quat, Vec3};
use serde_json::{Map, Value};
use std::{collections::HashMap, path::Path};

type Extras = Map<String, Value>;

fn validate(e: &Extras, name: &str, object: bool, r: &mut Report) {
    for (k, v) in e {
        let number = |max: f64| v.as_f64().is_some_and(|x| (0.0..=max).contains(&x));
        let ok = match k.as_str() {
            "height_map" | "scatter_mesh" => v.as_str().is_some_and(|s| !s.is_empty()),
            "displace_mode" => matches!(v.as_str(), Some("geometry" | "normal")),
            "subdivisions" | "scatter_seed" => v.is_u64(),
            "scatter_align" => boolean(v).is_some(),
            "scatter_slope" => number(180.),
            "scatter_turn" => number(360.),
            "scatter_density" => number(f64::MAX),
            "scatter_spacing" | "displace_scale" => number(f32::MAX as f64),
            "scatter_scale_min" | "scatter_scale_max" => number(f32::MAX as f64) && v.as_f64().unwrap() as f32 > 0.,
            _ => continue,
        };
        let scatter = k.starts_with("scatter_");
        if !ok
            || (scatter && (!object || !e.contains_key("scatter_mesh")))
            || (!scatter && !e.contains_key("height_map"))
        {
            r.error(
                if scatter { SCATTER_INVALID } else { DISPLACE_INVALID },
                name,
                format!("{k} = {v}"),
                if scatter {
                    "node scatter_mesh and valid scatter values"
                } else {
                    "height_map and valid displacement values"
                },
            );
        }
    }
}
fn num(e: &Extras, k: &str, d: f64) -> f64 {
    e.get(k).and_then(Value::as_f64).unwrap_or(d)
}
fn triangles(mesh: &SrcMesh) -> u64 {
    mesh.prims.iter().map(|p| p.triangles() as u64).sum()
}

pub(super) fn apply(m: &mut Model, r: &mut Report) {
    if !m
        .nodes
        .iter()
        .map(|n| &n.extras)
        .chain(m.materials.iter().map(|a| &a.extras))
        .any(|e| e.keys().any(|k| dressing_key(k)))
    {
        return;
    }
    for a in &m.materials {
        validate(&a.extras, &a.name, false, r)
    }
    let props = props(&m.nodes);
    let mut moving = vec![false; m.nodes.len()];
    for c in m.clips.iter().flat_map(|c| &c.channels) {
        moving[c.node] = true
    }
    let mut total = 0;
    for (i, n) in m.nodes.iter().enumerate() {
        moving[i] |= n.parent.is_some_and(|j| moving[j]);
        validate(&n.extras, &n.name, true, r);
        if let Some(id) = n.mesh.filter(|_| props[i].trigger.is_none()) {
            total += triangles(&m.meshes[id])
        } else {
            for (key, code) in [("height_map", DISPLACE_INVALID), ("scatter_mesh", SCATTER_INVALID)] {
                if n.extras.contains_key(key) {
                    r.error(code, &n.name, key, "a visible mesh")
                }
            }
        }
    }
    let available = |i: usize, count: u64, total: u64| {
        let kind = props[i].kind.as_deref().unwrap_or("prop");
        let limit = TRIANGLE_BUDGETS.iter().find(|b| b.0 == kind).map_or(800, |b| b.1 as u64);
        limit.min(SCENE_TRIANGLES.saturating_sub(total.saturating_sub(count)))
    };
    let originals = m.meshes.len();
    let mut variants = HashMap::new();
    for (i, pr) in props.iter().enumerate() {
        let n = &m.nodes[i];
        let Some(id) = n.mesh.filter(|_| pr.trigger.is_none()) else { continue };
        let mesh = &m.meshes[id];
        let settings = |p: &Prim| {
            let e = if n.extras.contains_key("height_map") {
                &n.extras
            } else {
                m.materials.get(p.material?).map(|a| &a.extras)?
            };
            Some((
                e.get("height_map")?.as_str()?,
                e.get("displace_mode").and_then(Value::as_str) == Some("normal"),
                (num(e, "displace_scale", 0.1) as f32).to_bits(),
                e.get("subdivisions").and_then(Value::as_u64).unwrap_or(1),
            ))
        };
        let Some((file, normal, bits, levels)) = mesh.prims.iter().find_map(settings) else { continue };
        if mesh.prims.iter().any(|p| settings(p) != Some((file, normal, bits, levels)) || p.uv0.is_empty())
            || (!normal && (pr.breakable || n.skin.is_some()))
        {
            r.error(
                DISPLACE_INVALID,
                &n.name,
                "mixed settings, missing UV0, skin or fracture",
                "one height setup across UV-mapped primitives; geometry requires rigid non-breakable mesh",
            );
            continue;
        }
        let base = triangles(mesh);
        let limit = available(i, base, total);
        let count = if normal { base } else { base.saturating_mul(4u64.saturating_pow(levels.min(32) as u32)) };
        if count > limit {
            let max = if limit < base { "none".into() } else { (limit / base).ilog(4).to_string() };
            r.error(
                DRESS_BUDGET,
                &n.name,
                format!("{count} object triangles, {} scene", (total - base).saturating_add(count)),
                format!("{limit} available, subdivisions <= {max}"),
            );
            continue;
        }
        let detail = pr.detail_texture
            || mesh
                .prims
                .iter()
                .filter_map(|p| p.material)
                .any(|a| m.materials[a].extras.get("detail_texture").and_then(boolean) == Some(true));
        let key = (id, file.to_owned(), normal, bits, levels, detail);
        if let Some(&variant) = variants.get(&key) {
            m.nodes[i].mesh = Some(variant);
            total += count - base;
            continue;
        }
        let dir = Path::new(&r.file).parent().unwrap_or(Path::new("."));
        let data = m
            .images
            .iter()
            .find(|im| im.name == file)
            .map_or_else(|| crate::source::load_uri(dir, file), |im| Ok(im.data.clone()));
        let pixels = data.and_then(|data| {
            let (w, h) = tex::dimensions(&data)?;
            let max = if detail { MAX_DETAIL_TEXTURE } else { MAX_TEXTURE };
            if !w.is_power_of_two() || !h.is_power_of_two() || w.max(h) > max {
                return Err(format!("{w}x{h}, need power of two <= {max}"));
            }
            tex::decode(&data)
        });
        let image = match pixels {
            Ok(im) => im,
            Err(e) => {
                r.error(DISPLACE_INVALID, &n.name, format!("{file}: {e}"), "named image or local PNG/JPEG");
                continue;
            }
        };
        let mut result = mesh.clone();
        let scale = f32::from_bits(bits);
        if normal {
            let data = normal_map(&image, scale);
            let index = m.images.len();
            m.images.push(Image { name: format!("{file}:normal"), data });
            let mut slots = HashMap::new();
            for p in &mut result.prims {
                if let Some(&id) = slots.get(&p.material) {
                    p.material = Some(id);
                    continue;
                }
                let mut mat = p.material.map(|a| m.materials[a].clone()).unwrap_or_else(|| Material {
                    name: "height".into(),
                    base_color: [1.; 4],
                    roughness: 1.,
                    metallic: 1.,
                    ..Default::default()
                });
                mat.normal_image = Some(index);
                slots.insert(p.material, m.materials.len());
                p.material = Some(m.materials.len());
                m.materials.push(mat);
            }
        } else {
            displace(&mut result, &image, scale, levels);
            if result.prims.iter().flat_map(|p| &p.positions).any(|v| !Vec3::from(*v).is_finite()) {
                r.error(DISPLACE_INVALID, &n.name, "overflow", "smaller scale");
                continue;
            }
        }
        total += count - base;
        variants.insert(key, m.meshes.len());
        m.nodes[i].mesh = Some(m.meshes.len());
        m.meshes.push(result);
    }
    for (i, pr) in props.iter().enumerate() {
        let n = &m.nodes[i];
        let Some(id) = n.mesh.filter(|_| pr.trigger.is_none()) else { continue };
        let Some(name) = n.extras.get("scatter_mesh").and_then(Value::as_str) else { continue };
        let mut ids = m.meshes[..originals].iter().enumerate().filter(|x| x.1.name == name).map(|x| x.0);
        let Some(target) = ids.next() else {
            let names: Vec<_> = m.meshes[..originals].iter().map(|mesh| mesh.name.as_str()).collect();
            r.error(SCATTER_INVALID, &n.name, name, format!("mesh name, closest: {}", closest(name, &names)));
            continue;
        };
        let mesh = &m.meshes[id];
        let prototype = &m.meshes[target];
        if ids.next().is_some()
            || prototype.prims.is_empty()
            || mesh.name == name
            || moving[i]
            || pr.breakable
            || n.skin.is_some()
            || prototype.prims.iter().any(|p| {
                !p.joints.is_empty() || p.material.is_some_and(|a| m.materials[a].extras.contains_key("height_map"))
            })
        {
            r.error(
                SCATTER_INVALID,
                &n.name,
                name,
                "static non-breakable surface and distinct unique rigid prototype without height modifiers",
            );
            continue;
        }
        let base = triangles(mesh);
        let cost = triangles(prototype);
        let limit = available(i, base, total);
        match scatter(n, mesh, target, pr, limit.saturating_sub(base) / cost) {
            Ok(nodes) => {
                total += cost * nodes.len() as u64;
                m.nodes.extend(nodes)
            }
            Err((count, max)) => {
                if max < 0. {
                    r.error(
                        SCATTER_INVALID,
                        &n.name,
                        "scale range, area or transform",
                        "finite world geometry and 0 < min <= max",
                    )
                } else {
                    let extra = count.saturating_mul(cost);
                    r.error(
                        DRESS_BUDGET,
                        &n.name,
                        format!(
                            "{} object triangles, {} scene",
                            base.saturating_add(extra),
                            total.saturating_add(extra)
                        ),
                        format!("{limit} available, scatter_density <= {max}"),
                    )
                }
            }
        }
    }
}

fn normal_map(im: &Pixels, scale: f32) -> Vec<u8> {
    let (w, h) = (im.width, im.height);
    let at = |x: u32, y: u32| im.rgba[((x % w + y % h * w) * 4) as usize] as f32 / 255.;
    let mut pixels = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let dx = (at(x + w - 1, y) - at(x + 1, y)) * w as f32 * 0.5;
            let dy = (at(x, y + h - 1) - at(x, y + 1)) * h as f32 * 0.5;
            let n = glam::DVec3::new(dx as f64 * scale as f64, dy as f64 * scale as f64, 1.).normalize();
            pixels.extend(n.to_array().map(|v| ((v + 1.) * 127.5).round() as u8));
        }
    }
    let mut data = Vec::new();
    let mut enc = png::Encoder::new(&mut data, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.write_header().unwrap().write_image_data(&pixels).unwrap();
    data
}

fn midpoint<const N: usize>(a: &mut Vec<[f32; N]>, i: usize, j: usize) {
    if !a.is_empty() {
        a.push(std::array::from_fn(|k| a[i][k] * 0.5 + a[j][k] * 0.5))
    }
}
fn displace(mesh: &mut SrcMesh, im: &Pixels, scale: f32, levels: u64) {
    // One offset per geometric point, even across material, UV and hard-normal splits.
    let mut offsets = HashMap::new();
    let key = |v: [f32; 3]| v.map(|x| if x == 0. { 0 } else { x.to_bits() });
    for p in &mut mesh.prims {
        if p.normals.is_empty() {
            p.normals = geom::smooth_normals(p)
        }
        for _ in 0..levels {
            let mut edges = HashMap::new();
            let old = std::mem::take(&mut p.indices);
            for &[a, b, c] in old.as_chunks::<3>().0 {
                let [x, y, z] = [(a, b), (b, c), (c, a)].map(|(u, v)| {
                    *edges.entry((u.min(v), u.max(v))).or_insert_with(|| {
                        let (i, j) = (u as usize, v as usize);
                        midpoint(&mut p.positions, i, j);
                        midpoint(&mut p.normals, i, j);
                        midpoint(&mut p.uv0, i, j);
                        midpoint(&mut p.uv1, i, j);
                        p.positions.len() as u32 - 1
                    })
                });
                p.indices.extend([a, x, z, x, b, y, z, y, c, x, y, z]);
            }
        }
        for ((&pos, &normal), &[u, v]) in p.positions.iter().zip(&p.normals).zip(&p.uv0) {
            let coord = |v: f32, w: u32| ((v.rem_euclid(1.) * w as f32) as u32) % w;
            let i = coord(u, im.width) + im.width * coord(v, im.height);
            let entry = offsets.entry(key(pos)).or_insert((Vec3::ZERO, 0.));
            entry.0 += Vec3::from(normal).normalize_or_zero() * (im.rgba[4 * i as usize] as f32 / 255.);
            entry.1 += 1.;
        }
    }
    for p in &mut mesh.prims {
        for pos in &mut p.positions {
            let (sum, count) = offsets[&key(*pos)];
            *pos = (Vec3::from(*pos) + sum * (scale / count)).to_array()
        }
        p.normals = geom::smooth_normals(p);
    }
}

// Sample by cumulative eligible world area. The seed belongs to this surface alone.
fn scatter(n: &Node, mesh: &SrcMesh, target: usize, pr: &Props, capacity: u64) -> Result<Vec<Node>, (u64, f64)> {
    let e = &n.extras;
    let min = num(e, "scatter_scale_min", 1.) as f32;
    let max = num(e, "scatter_scale_max", 1.) as f32;
    let slope = match num(e, "scatter_slope", 90.) {
        90. => 0.,
        x => x.to_radians().cos() as f32,
    };
    let spacing = num(e, "scatter_spacing", 0.);
    let turn = num(e, "scatter_turn", 360.).to_radians() as f32;
    let align = e.get("scatter_align").and_then(boolean).unwrap_or(false);
    if min > max || min <= 0. || max.is_infinite() {
        return Err((0, -1.));
    }
    let faces = || {
        mesh.prims.iter().flat_map(|p| {
            p.indices.as_chunks::<3>().0.iter().filter_map(move |t| {
                let [a, b, c] = t.map(|i| n.world.transform_point3(Vec3::from(p.positions[i as usize])));
                let cross = (b - a).cross(c - a);
                let length = cross.length();
                let up = cross / length;
                if length == 0. || up.y < slope {
                    return None;
                }
                Some((length as f64 * 0.5, a, b, c, up))
            })
        })
    };
    let area: f64 = faces().map(|f| f.0).sum();
    if !area.is_finite() {
        return Err((0, -1.));
    }
    let count = (num(e, "scatter_density", 1.) * area).ceil() as u64;
    if count == 0 {
        return Ok(vec![]);
    }
    if count > capacity {
        let mut limit = capacity as f64 / area;
        if limit * area > capacity as f64 {
            limit = limit.next_down()
        }
        return Err((count, limit));
    }
    let mut sum = 0.;
    let table: Vec<_> = faces()
        .map(|mut f| {
            sum += f.0;
            f.0 = sum;
            f
        })
        .collect();
    let mut seed = e.get("scatter_seed").and_then(Value::as_u64).unwrap_or(0);
    let mut rand = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 40) as f32 / 16777216.
    };
    let mut out = vec![];
    let mut cells: HashMap<[i64; 3], Vec<glam::DVec3>> = HashMap::new();
    let mut extras = Extras::new();
    if let Some(zone) = &pr.zone {
        extras.insert("zone".into(), zone.clone().into());
    }
    if let Some(kind) = &pr.kind {
        extras.insert("kind".into(), kind.clone().into());
    }
    'sample: for _ in 0..count {
        let pick = rand() as f64 * area;
        let (_, a, b, c, up) = table[table.partition_point(|f| f.0 <= pick)];
        let u = rand().sqrt();
        let pos = a.lerp(b.lerp(c, rand()), u);
        if spacing > 0. {
            let q = pos.as_dvec3();
            let [x, y, z] = q.to_array().map(|v| (v / spacing).floor() as i64);
            for i in -1..=1 {
                for j in -1..=1 {
                    for k in -1..=1 {
                        let key = [x.saturating_add(i), y.saturating_add(j), z.saturating_add(k)];
                        if cells.get(&key).is_some_and(|points| points.iter().any(|p| p.distance(q) < spacing)) {
                            continue 'sample;
                        }
                    }
                }
            }
            cells.entry([x, y, z]).or_default().push(q);
        }
        let s = Vec3::splat(min + (max - min) * rand());
        let yaw = Quat::from_rotation_y(turn * rand());
        let rot = if align { Quat::from_rotation_arc(Vec3::Y, up) * yaw } else { yaw };
        let world = Mat4::from_scale_rotation_translation(s, rot, pos);
        if !world.is_finite() || !world.determinant().is_finite() || world.determinant() <= 0. {
            return Err((0, -1.));
        }
        out.push(Node {
            name: format!("{}:scatter", n.name),
            parent: None,
            t: pos.to_array(),
            r: rot.to_array(),
            s: s.to_array(),
            world,
            mesh: Some(target),
            skin: None,
            extras: extras.clone(),
        });
    }
    Ok(out)
}
