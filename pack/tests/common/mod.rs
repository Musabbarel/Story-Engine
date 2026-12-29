//! Builds GLB files in memory for tests and the measurement example.
#![allow(dead_code)]

use serde_json::{Value, json};

#[derive(Default)]
pub struct Glb {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    pub meshes: Vec<Value>,
    pub materials: Vec<Value>,
    pub nodes: Vec<Value>,
    /// Indices of nodes without a parent.
    pub roots: Vec<usize>,
    images: Vec<Value>,
    textures: Vec<Value>,
    pub skins: Vec<Value>,
    pub animations: Vec<Value>,
}

impl Glb {
    pub fn view(&mut self, data: &[u8]) -> usize {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
        self.views.push(json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": data.len()}));
        self.bin.extend_from_slice(data);
        self.views.len() - 1
    }

    fn accessor(&mut self, data: &[u8], component: u32, count: usize, kind: &str) -> usize {
        let view = self.view(data);
        let mut a = json!({"bufferView": view, "componentType": component, "count": count, "type": kind});
        // POSITION accessors must carry bounds; harmless on others.
        if kind == "VEC3" {
            a["min"] = json!([-1e6, -1e6, -1e6]);
            a["max"] = json!([1e6, 1e6, 1e6]);
        }
        if kind == "SCALAR" && component == 5126 {
            a["min"] = json!([0.0]);
            a["max"] = json!([1e6]);
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }

    pub fn floats(&mut self, data: &[f32], per: usize, kind: &str) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.accessor(&bytes, 5126, data.len() / per, kind)
    }

    pub fn png(&mut self, name: &str, w: u32, h: u32, rgba: &[u8]) -> usize {
        let mut file = Vec::new();
        let mut e = png::Encoder::new(&mut file, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(rgba).unwrap();
        self.image(name, "image/png", &file)
    }

    /// An image from file bytes; returns the texture index.
    pub fn image(&mut self, name: &str, mime: &str, file: &[u8]) -> usize {
        let view = self.view(file);
        self.images.push(json!({"name": name, "bufferView": view, "mimeType": mime}));
        self.textures.push(json!({"source": self.images.len() - 1}));
        self.textures.len() - 1
    }

    pub fn material(&mut self, name: &str, texture: Option<usize>) -> usize {
        let mut m = json!({"name": name, "pbrMetallicRoughness": {"metallicFactor": 0.0}});
        if let Some(t) = texture {
            m["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": t});
        }
        self.materials.push(m);
        self.materials.len() - 1
    }

    /// One primitive: positions, uvs and triangle indices.
    pub fn prim(&mut self, pos: &[[f32; 3]], uv: &[[f32; 2]], idx: &[u32], material: Option<usize>) -> Value {
        let p = self.floats(pos.as_flattened(), 3, "VEC3");
        let t = self.floats(uv.as_flattened(), 2, "VEC2");
        let bytes: Vec<u8> = idx.iter().flat_map(|v| v.to_le_bytes()).collect();
        let i = self.accessor(&bytes, 5125, idx.len(), "SCALAR");
        let mut prim = json!({"attributes": {"POSITION": p, "TEXCOORD_0": t}, "indices": i});
        if let Some(m) = material {
            prim["material"] = json!(m);
        }
        prim
    }

    /// A flat grid of `n` x `n` quads, 1 m on a side: 2n² triangles with shared vertices
    /// written out separately, as exporters often do.
    pub fn grid(&mut self, name: &str, n: u32, material: Option<usize>) -> usize {
        let (mut pos, mut uv, mut idx) = (Vec::new(), Vec::new(), Vec::new());
        for y in 0..n {
            for x in 0..n {
                let base = pos.len() as u32;
                for (dx, dy) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
                    let (u, v) = ((x + dx) as f32 / n as f32, (y + dy) as f32 / n as f32);
                    pos.push([u, v, 0.0]);
                    uv.push([u, v]);
                }
                idx.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
            }
        }
        let prim = self.prim(&pos, &uv, &idx, material);
        self.mesh(name, vec![prim])
    }

    pub fn mesh(&mut self, name: &str, prims: Vec<Value>) -> usize {
        self.meshes.push(json!({"name": name, "primitives": prims}));
        self.meshes.len() - 1
    }

    pub fn node(&mut self, node: Value) -> usize {
        self.nodes.push(node);
        self.roots.push(self.nodes.len() - 1);
        self.nodes.len() - 1
    }

    pub fn json(&self) -> Value {
        let mut doc = json!({
            "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": self.roots}],
            "nodes": self.nodes, "buffers": [{"byteLength": self.bin.len()}],
            "bufferViews": self.views, "accessors": self.accessors,
        });
        for (key, list) in [
            ("meshes", &self.meshes),
            ("materials", &self.materials),
            ("images", &self.images),
            ("textures", &self.textures),
            ("skins", &self.skins),
            ("animations", &self.animations),
        ] {
            if !list.is_empty() {
                doc[key] = json!(list);
            }
        }
        doc
    }

    pub fn bytes_of(&self, doc: &Value) -> Vec<u8> {
        let mut json = serde_json::to_vec(doc).unwrap();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut bin = self.bin.clone();
        bin.resize(bin.len().next_multiple_of(4), 0);
        let total = 12 + 8 + json.len() + 8 + bin.len();
        let mut out = b"glTF".to_vec();
        out.extend(2u32.to_le_bytes());
        out.extend((total as u32).to_le_bytes());
        for (kind, chunk) in [(b"JSON", &json), (b"BIN\0", &bin)] {
            out.extend((chunk.len() as u32).to_le_bytes());
            out.extend(kind);
            out.extend(chunk);
        }
        out
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.bytes_of(&self.json())
    }
}

/// Deterministic noise.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// A brick-like pattern: smooth colour areas with hard edges, like game textures.
pub fn pattern(w: u32, h: u32, seed: u64) -> Vec<u8> {
    let mut rng = Rng(seed * 2 + 1);
    let base = [rng.below(200) as u32, rng.below(200) as u32, rng.below(200) as u32];
    (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            let mortar = y % 16 < 2 || (x + 16 * (y / 16 % 2)) % 32 < 2;
            let shade = (x * 20 / w + y * 20 / h) + rng.below(12) as u32;
            let c = base.map(|c| if mortar { 180 + shade / 4 } else { c + shade }.min(255) as u8);
            [c[0], c[1], c[2], 255]
        })
        .collect()
}

/// Extrude a CCW polygon star-shaped about the origin.
pub fn prism(ring: &[[f32; 2]], depth: f32) -> (Vec<[f32; 3]>, Vec<u32>) {
    let n = ring.len() as u32;
    let mut p = Vec::new();
    for z in [-depth / 2., depth / 2.] {
        p.extend(ring.iter().map(|&[x, y]| [x, y, z]));
    }
    p.extend([[0., 0., -depth / 2.], [0., 0., depth / 2.]]);
    let mut idx = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        idx.extend([2 * n, j, i, 2 * n + 1, i + n, j + n, i, j, j + n, i, j + n, i + n]);
    }
    (p, idx)
}

pub fn box_mesh(g: &mut Glb, size: [f32; 3], mat: Option<usize>) -> usize {
    let mut p = Vec::new();
    let mut uv = Vec::new();
    let mut idx = Vec::new();
    for k in 0..3 {
        for sign in [-1., 1.] {
            let start = p.len() as u32;
            for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                let mut v = [0.; 3];
                v[k] = sign;
                v[(k + 1) % 3] = x * sign;
                v[(k + 2) % 3] = y;
                p.push(std::array::from_fn(|i| v[i] * size[i] * 0.5));
                uv.push([(1. + x) * 0.5, (1. - y) * 0.5]);
            }
            idx.extend([0, 1, 2, 0, 2, 3].map(|i| start + i));
        }
    }
    let prim = g.prim(&p, &uv, &idx, mat);
    g.mesh("box", vec![prim])
}
