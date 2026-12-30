mod common;

use std::path::PathBuf;

use common::{Glb, Rng, pattern};
use serde_json::{Value, json};
use story_engine_pack::package::{MAGIC, NONE, SECTIONS, crc32};
use story_engine_pack::{Package, Report, bake, build, cached, check, pack, tex};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("story-engine-pack-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(name: &str, bytes: &[u8]) -> PathBuf {
    let path = temp(name).join("scene.glb");
    std::fs::write(&path, bytes).unwrap();
    path
}

fn built(name: &str, g: &Glb) -> (Package, Report) {
    let (p, r) = build(&write(name, &g.bytes()), true);
    (p.unwrap_or_else(|| panic!("{r}")), r)
}

fn codes(name: &str, bytes: &[u8]) -> Vec<&'static str> {
    let r = check(&write(name, bytes));
    r.errors.iter().map(|e| e.info.code).collect()
}

/// A small scene using every record type.
fn town() -> Glb {
    let mut g = Glb::default();
    let brick = g.png("brick", 64, 64, &pattern(64, 64, 1));
    let mut leaf_pixels = pattern(32, 32, 2);
    leaf_pixels.as_chunks_mut::<4>().0.iter_mut().enumerate().for_each(|(i, p)| p[3] = if i % 5 < 2 { 255 } else { 0 });
    let leaf = g.png("leaf", 32, 32, &leaf_pixels);
    let wall = g.material("wall", Some(brick));
    let leaves = g.material("leaves", Some(leaf));
    g.materials[leaves]["alphaMode"] = json!("MASK");
    g.materials[wall]["normalTexture"] = json!({"index": brick});
    let house = g.grid("house", 8, Some(wall));
    let bush = g.grid("bush", 2, Some(leaves));
    let floor = g.grid("floor", 1, Some(wall));
    let crate_mesh = common::box_mesh(&mut g, [1.; 3], Some(wall));
    // Two static houses merge into one mesh of the zone; bushes share one mesh.
    for x in 0..2 {
        g.node(json!({"name": format!("house{x}"), "mesh": if x == 0 { house } else { g.meshes.len() }, "translation": [x * 3, 0, 0],
            "extras": {"light_static": 1, "zone": "square", "kind": "building"}}));
    }
    g.meshes.push(g.meshes[house].clone());
    for x in 0..3 {
        g.node(json!({"name": format!("bush{x}"), "mesh": bush, "translation": [x, 2, 0], "extras": {"light_static": true}}));
    }
    g.node(
        json!({"name": "crate", "mesh": crate_mesh, "scale": [2, 2, 2], "extras": {"collider": "box", "breakable": true,
        "break_material": "wood", "break_pieces": 12, "break_event": "crate_broken", "break_threshold": 3.5}}),
    );
    g.node(json!({"name": "start", "translation": [1, 2, 3], "extras": {"spawn": "player"}}));
    g.node(json!({"name": "floor", "mesh": floor, "extras": {"collider": "mesh"}}));
    g
}

/// A skinned two-bone character with one clip.
fn character(bones: usize, names: &[&str]) -> Glb {
    let mut g = Glb::default();
    let pos = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let mut prim = g.prim(&pos, &[[0.0; 2]; 3], &[0, 1, 2], None);
    g.view(&[0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    let weights = g.floats(&[0.5, 0.5, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0], 4, "VEC4");
    let mut doc_joints = Vec::new();
    for i in 0..bones {
        let name = names.get(i).map_or_else(|| format!("bone{i}"), |n| (*n).to_owned());
        g.nodes.push(json!({"name": name}));
        doc_joints.push(g.nodes.len() - 1);
    }
    let children: Vec<usize> = doc_joints[1..].to_vec();
    g.nodes[doc_joints[0]]["children"] = json!(children);
    g.roots.push(doc_joints[0]);
    let time = g.floats(&[0.0, 1.0], 1, "SCALAR");
    let move_to = g.floats(&[0.0, 0.0, 0.0, 0.0, 1.0, 0.0], 3, "VEC3");
    g.animations.push(json!({"name": "walk", "samplers": [{"input": time, "output": move_to}],
        "channels": [{"sampler": 0, "target": {"node": doc_joints[1], "path": "translation"}}]}));
    prim["attributes"]["WEIGHTS_0"] = json!(weights);
    let accessor = g.json()["accessors"].as_array().unwrap().len();
    prim["attributes"]["JOINTS_0"] = json!(accessor);
    let mesh = g.mesh("man", vec![prim]);
    g.skins.push(json!({"name": "rig", "joints": doc_joints}));
    g.node(json!({"name": "man", "mesh": mesh, "skin": 0, "extras": {"kind": "character"}}));
    g
}

/// `character` needs a U8 VEC4 accessor, which the builder has no call for.
fn character_bytes(g: &Glb) -> Vec<u8> {
    let mut doc = g.json();
    let views = doc["bufferViews"].as_array().unwrap();
    let joints = views.iter().position(|v| v["byteLength"] == 12).unwrap();
    doc["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"bufferView": joints, "componentType": 5121, "count": 3, "type": "VEC4"}));
    g.bytes_of(&doc)
}

#[test]
fn round_trip_keeps_every_record() {
    let path = write("round", &town().bytes());
    let out = path.with_extension("pak");
    let report = pack(&path, &out, None);
    assert!(report.ok(), "{report}");
    let (built, _) = build(&path, true);
    let built = built.unwrap();
    let loaded = Package::load(&out).unwrap();
    assert_eq!(loaded, built);
    assert_eq!(report.stats.package_bytes as u64, std::fs::metadata(&out).unwrap().len());
    assert_eq!(std::fs::read_dir(out.parent().unwrap()).unwrap().count(), 2, "no temporary file left");

    // houses merged into one, bush x3, crate, floor.
    assert_eq!(loaded.instances.len(), 6);
    let merged: Vec<_> = loaded.instances.iter().filter(|i| i.flags & 2 != 0).collect();
    assert_eq!(merged.len(), 1);
    assert_eq!(loaded.name(merged[0].zone), "square");
    assert_eq!(loaded.meshes[merged[0].mesh as usize].index_count, 2 * 128 * 3);
    assert_eq!(loaded.meshes[merged[0].mesh as usize].max[0], 4.0);
    let bushes: Vec<u32> = loaded
        .instances
        .iter()
        .filter(|i| loaded.name(loaded.nodes[i.node as usize].name).starts_with("bush"))
        .map(|i| i.mesh)
        .collect();
    assert_eq!(bushes, [bushes[0]; 3]);
    // 8x8 quads written as 256 loose vertices share 81.
    assert_eq!(loaded.meshes[merged[0].mesh as usize].vertex_count, 162);
    assert_eq!(loaded.colliders.len(), 2);
    assert_eq!((loaded.colliders[0].kind, loaded.colliders[0].size), (0, [0.5, 0.5, 0.5]));
    assert_eq!((loaded.colliders[1].kind, loaded.colliders[1].point_count, loaded.colliders[1].index_count), (4, 4, 6));
    let b = &loaded.breakables[0];
    assert_eq!((b.material, b.pieces, b.threshold, loaded.name(b.event)), (2, 12, 3.5, "crate_broken"));
    assert_eq!((loaded.volumes[0].kind, loaded.volumes[0].min), (1, [1.0, 2.0, 3.0]));

    let mesh = &loaded.meshes[merged[0].mesh as usize];
    let (v, i) = (loaded.mesh_vertices(mesh), loaded.mesh_indices(mesh));
    assert_eq!((v.len(), i.len()), (162, 768));
    assert_eq!(v[0].normal, [0, 0, 127, 0]);
    assert!(report.stats.max_uv_error < 0.001 && report.stats.max_normal_error_deg < 1.0, "{report}");
    assert!(report.stats.acmr_after <= report.stats.acmr_before, "{report}");
    let formats: Vec<_> = loaded.textures.iter().map(|t| (loaded.name(t.name).to_owned(), t.format, t.mips)).collect();
    assert_eq!(formats, [("brick".into(), 1, 7), ("brick".into(), 5, 7), ("leaf".into(), 3, 6)]);
}

#[test]
fn skin_and_clip_survive() {
    let g = character(2, &["hips", "spine"]);
    let (p, r) = build(&write("skin", &character_bytes(&g)), true);
    let p = p.unwrap_or_else(|| panic!("{r}"));
    assert_eq!(p.joints.len(), 2);
    assert_eq!((p.meshes[0].skin, p.meshes[0].first_skin), (0, 0));
    assert_eq!(p.skin_vertices.len(), 3 * 8);
    assert!(p.skin_vertices.chunks(8).all(|v| v[4..].iter().map(|&w| u32::from(w)).sum::<u32>() == 255));
    let c = &p.channels[0];
    assert_eq!((p.name(c.clip_name), p.name(p.nodes[c.node as usize].name), c.path, c.count), ("walk", "spine", 0, 2));
    assert_eq!(p.anim[c.first_time as usize..][..2], [0.0, 1.0]);
    assert_eq!(p.anim[c.first_value as usize + 4], 1.0);
    assert_eq!(Package::from_bytes(&p.to_bytes()).unwrap(), p);
}

#[test]
fn same_input_gives_identical_bytes() {
    let path = write("same", &town().bytes());
    let bytes = || build(&path, true).0.unwrap().to_bytes();
    assert_eq!(bytes(), bytes());
}

#[test]
fn block_compression_matches_the_source() {
    let p = tex::Pixels { width: 64, height: 64, rgba: pattern(64, 64, 3) };
    for (format, channels, min_db) in [(1, 3, 32.0), (3, 4, 33.0), (5, 2, 40.0)] {
        let mut data = Vec::new();
        tex::encode(&p, format, &mut data);
        let db = tex::psnr(&p.rgba, &tex::decode_bc(&data, format, 64, 64), channels);
        assert!(db > min_db, "BC{format}: {db:.1} dB");
    }
    // A flat block is exact up to 565 rounding, a two-level alpha is exact.
    let flat = tex::Pixels { width: 4, height: 4, rgba: [[255, 0, 255, 0], [255, 0, 255, 255]].repeat(8).concat() };
    let mut data = Vec::new();
    tex::encode(&flat, 3, &mut data);
    assert_eq!(tex::decode_bc(&data, 3, 4, 4), flat.rgba);
}

#[test]
fn mips_average_in_linear_light_and_keep_alpha_coverage() {
    let checker: Vec<u8> =
        (0..16).flat_map(|i| if (i % 4 + i / 4) % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] }).collect();
    let chain = tex::mips(tex::Pixels { width: 4, height: 4, rgba: checker }, tex::Role::Color, 0.0);
    assert_eq!(chain.len(), 3);
    assert_eq!(chain[1].rgba[..4], [188, 188, 188, 255], "sRGB average of black and white is not 128");
    let mut rng = Rng(9);
    let rgba: Vec<u8> = (0..64 * 64).flat_map(|_| [50, 90, 30, rng.below(256) as u8]).collect();
    let chain = tex::mips(tex::Pixels { width: 64, height: 64, rgba }, tex::Role::Color, 0.75);
    let top = tex::coverage(&chain[0].rgba, 0.75, 1.0);
    assert!((top - 0.25).abs() < 0.03);
    for level in &chain[1..4] {
        let c = tex::coverage(&level.rgba, 0.75, 1.0);
        assert!((c - top).abs() < 0.06, "{} coverage {c} vs {top}", level.width);
    }
}

#[test]
fn jpeg_is_read() {
    // 8x8 grey baseline JPEG, written by hand.
    let mut j = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
    j.extend([1; 64]);
    j.extend([0xFF, 0xC0, 0, 11, 8, 0, 8, 0, 8, 1, 1, 0x11, 0]);
    for class in [0x00, 0x10] {
        j.extend([0xFF, 0xC4, 0, 20, class, 1]);
        j.extend([0; 15]);
        j.push(0);
    }
    j.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0, 0x3F, 0xFF, 0xD9]);
    let pixels = tex::decode(&j).unwrap();
    assert_eq!((pixels.width, pixels.height, &pixels.rgba[..4]), (8, 8, &[128, 128, 128, 255][..]));
}

/// A plane textured with an image of this size.
fn textured(w: u32, h: u32, extras: Value) -> Glb {
    let mut g = Glb::default();
    let t = g.png("t", w, h, &vec![200; (w * h * 4) as usize]);
    let m = g.material("m", Some(t));
    let mesh = g.grid("quad", 1, Some(m));
    g.node(json!({"name": "n", "mesh": mesh, "extras": extras}));
    g
}

#[test]
fn every_refusal() {
    let simple = |n: u32, extras: Value| {
        let mut g = Glb::default();
        let mesh = g.grid("g", n, None);
        g.node(json!({"name": "n", "mesh": mesh, "extras": extras}));
        g
    };
    let only = |g: &Glb, code: &str| assert_eq!(codes(code, &g.bytes()), [code]);
    assert_eq!(codes("e0701", b"not a gltf"), ["E0701"]);
    only(&textured(300, 256, json!({})), "E0703");
    only(&textured(512, 512, json!({})), "E0703");
    assert!(codes("detail", &textured(512, 512, json!({"detail_texture": true})).bytes()).is_empty());
    only(&simple(21, json!({})), "E0704");
    assert!(codes("kind", &simple(21, json!({"kind": "building"})).bytes()).is_empty());
    only(&simple(1, json!({"collider": "cube"})), "E0708");
    only(&simple(1, json!({"break_pieces": 40})), "E0708");
    only(&simple(1, json!({"skeleton": "humanoid"})), "E0707");
    only(&simple(6, json!({"collider": "hull", "kind": "building"})), "E0710");

    let mut mirrored = simple(1, json!({}));
    mirrored.nodes[0]["scale"] = json!([-1, 1, 1]);
    only(&mirrored, "E0710");

    let broken_image = textured(4, 4, json!({}));
    let mut doc = broken_image.json();
    let view = doc["images"][0]["bufferView"].as_u64().unwrap() as usize;
    doc["bufferViews"][view]["byteLength"] = json!(6);
    assert_eq!(codes("e0702", &broken_image.bytes_of(&doc)), ["E0702"]);

    let mut three = Glb::default();
    let prims = (0..3)
        .map(|i| {
            let m = three.material(&format!("m{i}"), None);
            three.prim(&[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], &[[0.0; 2]; 3], &[0, 1, 2], Some(m))
        })
        .collect();
    let mesh = three.mesh("three", prims);
    three.node(json!({"name": "n", "mesh": mesh}));
    only(&three, "E0706");

    let g = character(49, &[]);
    assert_eq!(codes("e0705", &character_bytes(&g)), ["E0705"]);
    let mut human = character(2, &["hips", "spine"]);
    human.nodes.last_mut().unwrap()["extras"] = json!({"skeleton": "humanoid"});
    let r = check(&write("e0707", &character_bytes(&human)));
    assert_eq!(r.errors[0].info.code, "E0707");
    assert!(r.errors[0].measured.contains("foot_l") && !r.errors[0].measured.contains("spine"), "{r}");

    // All problems of one file come at once, with object, value, limit and fix.
    let mut many = simple(21, json!({"collider": "cube"}));
    let m = many.meshes.len() - 1;
    many.node(json!({"name": "other", "mesh": m, "scale": [0, 1, 1], "extras": {"break_material": "cheese"}}));
    let r = check(&write("many", &many.bytes()));
    assert_eq!(r.errors.len(), 4, "{r}");
    let text = r.to_string();
    for part in [
        "E0704 triangle_budget",
        "scene.glb: n",
        "ölçülen: 882 triangles",
        "sınır: 800",
        "düzelt:",
        "bilgi: story-engine explain E0704",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    assert_eq!(r.to_json()["errors"].as_array().unwrap().len(), 4);
}

#[test]
fn hostile_gltf_is_refused_not_a_panic() {
    let mut g = Glb::default();
    let mesh = g.grid("g", 1, None);
    g.node(json!({"name": "n", "mesh": mesh}));
    let change = |name: &str, path: &str, v: Value| {
        let mut doc = g.json();
        *doc.pointer_mut(path).unwrap() = v;
        codes(name, &g.bytes_of(&doc))
    };
    assert_eq!(change("count", "/accessors/0/count", json!(1_000_000_000u64)), ["E0701"]);
    assert_eq!(change("view", "/bufferViews/0/byteLength", json!(1u64 << 40)), ["E0701"]);
    assert_eq!(change("type", "/accessors/2/componentType", json!(5126)), ["E0701"]);
    assert_eq!(change("uri", "/buffers/0", json!({"byteLength": 4, "uri": "../../etc/passwd"})), ["E0700"]);
    let mut cycle = g.json();
    cycle["nodes"][0]["children"] = json!([0]);
    assert_eq!(codes("cycle", &g.bytes_of(&cycle)), ["E0701"]);
}

#[test]
fn unknown_extras_warn_with_the_closest_name() {
    let mut g = Glb::default();
    let mesh = g.grid("g", 1, None);
    g.node(json!({"name": "n", "mesh": mesh, "extras": {"colider": "box"}}));
    let r = check(&write("warn", &g.bytes()));
    assert!(r.ok());
    assert_eq!(r.warnings[0].info.code, "E0709");
    assert!(r.warnings[0].limit.contains("`collider`"), "{r}");
}

/// Recomputes the checksums so a mutation reaches the structural checks.
fn reseal(b: &mut [u8]) {
    for i in 0..SECTIONS {
        let e = 32 + i * 24;
        let word = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let (off, len) = (word(e + 8) as usize, word(e + 16) as usize);
        if let Some(data) = off.checked_add(len).and_then(|end| b.get(off..end)) {
            let crc = crc32(data);
            b[e..e + 4].copy_from_slice(&crc.to_le_bytes());
        }
    }
    let crc = crc32(&b[32..32 + SECTIONS * 24]);
    b[24..28].copy_from_slice(&crc.to_le_bytes());
}

#[test]
fn corrupt_packages_give_coded_errors_never_a_panic() {
    let (town, _) = built("fuzz-town", &town());
    let skinned = character(2, &["hips", "spine"]);
    let man = build(&write("fuzz-man", &character_bytes(&skinned)), true).0.unwrap();
    let seeds = [town.to_bytes(), man.to_bytes()];
    assert_eq!(&seeds[0][..8], &MAGIC);
    let mut rng = Rng(0x5EED);
    let (mut refused, mut accepted) = (0, 0);
    for n in 0..120_000 {
        let mut b = seeds[n % 2].clone();
        for _ in 0..1 + rng.below(4) {
            let at = rng.below(b.len());
            match rng.below(5) {
                0 => b[at] ^= 1 << rng.below(8),
                1 => b[at] = rng.next() as u8,
                2 | 3 if b.len() >= 4 => {
                    // Big and boundary values in any 4-byte field.
                    let v = [0, 1, 2, NONE, NONE - 1, 1 << 31, 1 << 20, rng.next() as u32][rng.below(8)];
                    let at = (at & !3).min(b.len() - 4);
                    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
                }
                _ => b.truncate(at.max(1)),
            }
        }
        // Two thirds keep valid checksums.
        if n % 3 != 0 && b.len() >= 32 + SECTIONS * 24 {
            reseal(&mut b);
        }
        match Package::from_bytes(&b) {
            Ok(p) => {
                accepted += 1;
                // Whatever is accepted must be safe to use.
                for m in &p.meshes {
                    let v = p.mesh_vertices(m);
                    assert!(p.mesh_indices(m).iter().all(|&i| (i as usize) < v.len()));
                }
                for b in &p.breakables {
                    for piece in &p.pieces[b.first_piece as usize..][..b.pieces as usize] {
                        assert!(!p.hulls[piece.first_hull as usize..][..piece.hull_count as usize].is_empty());
                        assert!(!p.meshes[piece.first_mesh as usize..][..piece.mesh_count as usize].is_empty());
                    }
                }
                for t in &p.textures {
                    let data = &p.texture_data[t.offset as usize..][..t.len as usize];
                    assert!(!data.is_empty());
                }
            }
            Err(e) => {
                refused += 1;
                assert!(matches!(e.info.code, "E0711" | "E0712" | "E0715"), "{e}");
            }
        }
    }
    println!("refused {refused}, accepted {accepted}");
    assert!(refused > 60_000 && accepted > 1_000, "refused {refused}, accepted {accepted}");
}

#[test]
fn file_errors_and_external_buffers() {
    let mut g = Glb::default();
    let mesh = g.grid("g", 1, None);
    g.node(json!({"name": "n", "mesh": mesh}));
    // A .gltf with its buffer in a file next to it.
    let glb = g.bytes();
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let dir = temp("external");
    std::fs::write(dir.join("data.bin"), &glb[20 + json_len + 8..]).unwrap();
    let mut doc = g.json();
    doc["buffers"][0]["uri"] = json!("data.bin");
    std::fs::write(dir.join("scene.gltf"), doc.to_string()).unwrap();
    let (package, report) = build(&dir.join("scene.gltf"), true);
    assert!(package.is_some(), "{report}");

    assert_eq!(check(&dir.join("absent.glb")).errors[0].info.code, "E0700");
    let out = dir.join("no/such/folder/a.pak");
    assert_eq!(pack(&dir.join("scene.gltf"), &out, None).errors[0].info.code, "E0713");
    let mut old = package.unwrap().to_bytes();
    old[8] = 9;
    assert_eq!(Package::from_bytes(&old).unwrap_err().info.code, "E0712");
}

#[test]
fn profile_applies_to_nested_models_and_preview() {
    let root = temp("profiles");
    let dir = root.join("models");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("model.glb");
    let config = root.join("asset-profile.ron");
    let mut g = Glb::default();
    let mesh = g.grid("coat", 60, None);
    g.node(json!({"name":"coat","mesh":mesh,"extras":{"kind":"character"}}));
    std::fs::write(&path, g.bytes()).unwrap();
    std::fs::write(&config, r#""detailed""#).unwrap();
    assert!(check(&path).ok());
    assert!(pack(&path, &root.join("model.pak"), None).ok());
    assert!(story_engine_pack::build_separate(&path).1.ok());
    let local = dir.join("asset-profile.ron");
    std::fs::write(&local, r#""retro""#).unwrap();
    assert!(check(&path).errors[0].limit.contains("retro"));
    std::fs::write(&local, r#""detaled""#).unwrap();
    let e = check(&path).errors.remove(0);
    assert_eq!(e.info.code, "E0721");
    assert!(e.limit.contains("closest: detailed"));
    std::fs::remove_file(local).unwrap();
    for (extras, ok) in [
        (json!({"kind":"character"}), true),
        (json!({"kind":"building"}), true),
        (json!({"detail_texture":true}), true),
        (json!({"kind":"plant"}), false),
    ] {
        std::fs::write(&path, textured(1024, 4, extras).bytes()).unwrap();
        let r = check(&path);
        assert_eq!(r.ok(), ok, "{r}");
        if !ok {
            assert!(r.errors[0].limit.contains("detailed"));
        }
    }
}

#[test]
fn detailed_triangle_limits() {
    use story_engine_pack::profile::Profile;
    for (kind, limit) in [
        ("plant", 2500),
        ("prop", 2500),
        ("building", 8000),
        ("hands", 6000),
        ("character", 8000),
        ("vehicle", 5000),
        ("vehicle_interior", 10000),
    ] {
        assert_eq!(Profile::Detailed.triangles(kind), limit);
    }
}

/// The breakable crate of `town`, hit as a level of a first-person game.
#[test]
fn an_omitted_break_threshold_is_the_default_of_the_material() {
    use story_engine::combat::{Damage, NOBODY};
    use story_engine::fps::level::breakables;
    use story_engine::physics::{Bodies, BodiesConfig};
    let breaks = |threshold: Option<f32>, strength: f32| {
        let mut g = town();
        let node = g.nodes.iter_mut().find(|n| n["name"] == "crate").unwrap();
        match threshold {
            Some(t) => node["extras"]["break_threshold"] = json!(t),
            None => drop(node["extras"].as_object_mut().unwrap().remove("break_threshold")),
        }
        let (built, _) = built("threshold", &g);
        let level = Package::from_bytes(&built.to_bytes()).unwrap();
        let mut bodies = Bodies::new(BodiesConfig::default());
        let (mut fractures, _) = breakables(&level, &mut bodies, 1).unwrap();
        let target = Bodies::object(bodies.iter().next().unwrap().0);
        let (point, direction) = (glam::Vec3::X, glam::Vec3::NEG_X);
        let hit = Damage { source: NOBODY, target, amount: 0.0, point, direction, impulse: strength, kind: 0 };
        fractures.damage(&mut bodies, &hit, 0.5)
    };
    // Wood holds 3.5 N s.
    assert!(!breaks(None, 1.0) && breaks(None, 4.0));
    assert!(breaks(Some(0.0), 0.1) && !breaks(Some(9.0), 4.0));
}

#[test]
fn a_trigger_in_the_model_is_refused_because_nothing_reads_it() {
    let mut g = Glb::default();
    g.node(json!({"name": "gate_zone", "extras": {"trigger": "at_gate"}}));
    g.node(json!({"name": "quiet", "extras": {"trigger": false}}));
    let r = check(&write("trigger", &g.bytes()));
    assert_eq!(r.errors.len(), 1, "{r}");
    assert!(r.errors[0].info.code == "E0708" && r.errors[0].subject.ends_with("gate_zone"), "{r}");
    assert!(r.errors[0].limit.contains("Enter(Box("), "{r}");
}

#[test]
fn cached_packs_only_what_changed() {
    let glb = write("cached", &town().bytes());
    let pak = glb.with_file_name("out").join("town.pak");
    let age = |path: &std::path::Path, seconds: u64| {
        let to = std::time::SystemTime::now() - std::time::Duration::from_secs(seconds);
        std::fs::File::options().write(true).open(path).unwrap().set_modified(to).unwrap();
        to
    };
    let written = || pak.metadata().unwrap().modified().unwrap();
    let first = cached(&glb, &pak, None).unwrap();
    assert_eq!(first, Package::load(&pak).unwrap());

    age(&glb, 100);
    let old = age(&pak, 50);
    assert_eq!((cached(&glb, &pak, None).unwrap(), written()), (first.clone(), old), "nothing changed");
    let image = glb.with_file_name("height.png");
    std::fs::write(&image, "").unwrap();
    cached(&glb, &pak, None).unwrap();
    assert!(written() > old, "a newer image beside the model");
    age(&image, 100);
    let old = age(&pak, 50);
    let light = bake::Settings { samples: 1, bounces: 0, texels_per_metre: 1.0, ..bake::Settings::preview() };
    assert!(!cached(&glb, &pak, Some(light)).unwrap().lighting.is_empty() && written() > old, "light was asked for");

    let old = age(&pak, 50);
    std::fs::write(&glb, "no model").unwrap();
    assert!(!cached(&glb, &pak, None).unwrap_err().is_empty());
    assert_eq!(written(), old, "a broken model leaves the package");
    std::fs::remove_file(&glb).unwrap();
    assert_eq!(cached(&glb, &pak, None).unwrap_err()[0].info.code, "E0700");
}
