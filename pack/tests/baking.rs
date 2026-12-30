mod common;
use serde_json::json;
use story_engine_pack::{
    Package,
    bake::{self, Settings},
};
#[test]
fn glb_atlas_padding_threads_cache_and_corrupt_sections() {
    let mut g = common::Glb::default();
    let mesh = common::box_mesh(&mut g, [2., 2., 2.], None);
    g.node(json!({"mesh":mesh,"extras":{"light_static":true,"texels_per_metre":3}}));
    for i in 0..2 {
        g.node(json!({"translation":[0,3,i],"extras":{"light_layer":format!("lamp{i}")},"extensions":{"KHR_lights_punctual":{"light":0}}}));
    }
    let mut doc = g.json();
    doc["extensionsUsed"] = json!(["KHR_lights_punctual"]);
    doc["extensions"] = json!({"KHR_lights_punctual":{"lights":[{"type":"point","intensity":9}]}});
    let path = std::env::temp_dir().join(format!("story-engine-bake-{}.glb", std::process::id()));
    std::fs::write(&path, g.bytes_of(&doc)).unwrap();
    let run = |threads, cache| {
        let (p, r) = bake::build(&path, Settings { threads, samples: 1, ..Settings::preview() }, cache);
        assert!(r.ok(), "{r}");
        p.unwrap()
    };
    let mut p = run(1, None);
    let bytes = p.to_bytes();
    assert_eq!(bytes, run(8, None).to_bytes());
    assert_eq!(bytes, run(8, Some(&p)).to_bytes());
    std::fs::remove_file(path).unwrap();
    assert_eq!(Package::from_bytes(&bytes).unwrap(), p);
    assert_ne!(bake::combine(&p, 0, [false, false]).unwrap().color, bake::combine(&p, 0, [true, true]).unwrap().color);
    let l = bake::lighting(&p, 0, 2).unwrap();
    assert!(l.map.color.iter().any(|&v| v != 0));
    let l = bake::lighting(&p, 0, 0).unwrap();
    let side = l.map.width as usize;
    for first in 0..=1 {
        let pair = bake::layer_pair(&p, 0, first).unwrap();
        assert_eq!(pair.layers, 2);
        for k in 0..2 {
            let single = bake::lighting(&p, 0, first + k).unwrap();
            let range = k * side * side..(k + 1) * side * side;
            assert_eq!(&pair.color[range.clone()], single.map.color);
            assert_eq!(&pair.direction.unwrap()[range], single.map.direction.unwrap());
        }
    }
    let mut used = std::collections::HashMap::new();
    for m in &p.meshes {
        let v = p.mesh_vertices(m);
        for tri in p.mesh_indices(m).as_chunks::<3>().0 {
            let t = tri.map(|i| v[i as usize]);
            for vertex in t {
                let [x, y] = vertex.uv2.map(|v| v as usize * side / 65535);
                assert!(x >= 2 && y >= 2 && x + 2 < side && y + 2 < side);
                for a in x - 2..=x + 2 {
                    for b in y - 2..=y + 2 {
                        let normal = t[0].normal;
                        if let Some(old) = used.insert((a, b), normal) {
                            assert_eq!(normal, old)
                        }
                        assert_ne!(l.map.color[a + b * side], 0);
                    }
                }
            }
        }
    }
    p.lighting[0].counts = [u32::MAX; 3];
    assert!(Package::from_bytes(&p.to_bytes()).is_err());
    p.lighting[0].counts = [1; 3];
    p.light_data.pop();
    assert!(Package::from_bytes(&p.to_bytes()).is_err());
}
