//! The package file. Little endian.
//!
//! header (32 B): magic `ANGPAK01`, version u32, section count u32, file length u64,
//! crc32 of the section table u32, zero u32.
//! table: per section crc32 u32, element count u32, offset u64, length u64.
//! sections: in `SECTION` order, each starting on a 64-byte boundary, zero padded.
//!
//! Vertex, skin, index and texture sections are copied as they are into GPU buffers.

pub mod lighting;
use std::fs;
use std::io::Write as _;
use std::path::Path;

use angine_engine::core::error::{self, AngineError};
use angine_engine::render::Vertex;

pub const MAGIC: [u8; 8] = *b"ANGPAK01";
pub const VERSION: u32 = 3;
pub const ALIGN: usize = 64;
/// Largest package that is written or read.
pub const MAX_FILE: usize = 512 << 20;
const MAX_NAMES: usize = 1 << 20;
/// "No reference" in any index field.
pub const NONE: u32 = u32::MAX;

const HEADER: usize = 32;
const ENTRY: usize = 24;
pub const SECTIONS: usize = 22;
const SECTION: [&str; SECTIONS] = [
    "names",
    "vertices",
    "skin_vertices",
    "indices",
    "meshes",
    "textures",
    "texture_data",
    "materials",
    "nodes",
    "instances",
    "colliders",
    "points",
    "collider_indices",
    "volumes",
    "breakables",
    "skins",
    "clips",
    "anim",
    "pieces",
    "hulls",
    "lighting",
    "light_data",
];

trait Word: Sized {
    const BYTES: usize;
    fn put(&self, out: &mut Vec<u8>);
    fn get(b: &mut &[u8]) -> Self;
    fn finite(&self) -> bool {
        true
    }
}

fn take<const N: usize>(b: &mut &[u8]) -> [u8; N] {
    let (head, rest) = b.split_first_chunk::<N>().expect("section length was checked");
    *b = rest;
    *head
}

impl Word for u32 {
    const BYTES: usize = 4;
    fn put(&self, out: &mut Vec<u8>) {
        out.extend(self.to_le_bytes());
    }
    fn get(b: &mut &[u8]) -> Self {
        u32::from_le_bytes(take(b))
    }
}

impl Word for f32 {
    const BYTES: usize = 4;
    fn put(&self, out: &mut Vec<u8>) {
        out.extend(self.to_le_bytes());
    }
    fn get(b: &mut &[u8]) -> Self {
        f32::from_le_bytes(take(b))
    }
    fn finite(&self) -> bool {
        self.is_finite()
    }
}

impl<T: Word + Copy + Default, const N: usize> Word for [T; N] {
    const BYTES: usize = T::BYTES * N;
    fn put(&self, out: &mut Vec<u8>) {
        self.iter().for_each(|v| v.put(out));
    }
    fn get(b: &mut &[u8]) -> Self {
        let mut a = [T::default(); N];
        a.iter_mut().for_each(|v| *v = T::get(b));
        a
    }
    fn finite(&self) -> bool {
        self.iter().all(Word::finite)
    }
}

macro_rules! records {
    ($($(#[$doc:meta])* $name:ident { $($field:ident: $t:ty),+ })+) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        pub struct $name { $(pub $field: $t),+ }
        impl Word for $name {
            const BYTES: usize = 0 $(+ <$t as Word>::BYTES)+;
            fn put(&self, out: &mut Vec<u8>) { $(self.$field.put(out);)+ }
            fn get(b: &mut &[u8]) -> Self { Self { $($field: <$t as Word>::get(b)),+ } }
            fn finite(&self) -> bool { true $(&& self.$field.finite())+ }
        }
    )+};
}

records! {
    ZoneRec { zone:u32, switches:[u32;2], side:u32, origin:[f32;3], spacing:f32, counts:[u32;3], offset:u32, key:[u32;2] }
    /// Indices are relative to `first_vertex`. `first_skin` is `NONE` for rigid meshes.
    MeshRec { name: u32, first_vertex: u32, vertex_count: u32, first_index: u32, index_count: u32,
        material: u32, skin: u32, first_skin: u32, min: [f32; 3], max: [f32; 3] }
    /// `format`: 1 BC1, 3 BC3, 5 BC5. Mips follow each other in `texture_data` from `offset`.
    TextureRec { name: u32, format: u32, width: u32, height: u32, mips: u32, offset: u32, len: u32, srgb: u32 }
    /// `flags`: 1 double sided, 2 alpha test, 4 unlit.
    MaterialRec { name: u32, base: u32, normal: u32, emissive_map: u32, base_color: [f32; 4],
        emissive: [f32; 3], metallic: f32, roughness: f32, alpha_cutoff: f32, flags: u32 }
    /// Parents come before children. Local transform: translation, rotation (xyzw), scale.
    NodeRec { name: u32, parent: u32, t: [f32; 3], r: [f32; 4], s: [f32; 3] }
    /// `flags`: 1 light_static, 2 merged (world-space mesh, identity transform). Column major.
    InstanceRec { node: u32, mesh: u32, zone: u32, flags: u32, transform: [f32; 16] }
    /// `kind`: 0 box (size = half extents), 1 sphere (size.x = radius), 2 capsule along Y
    /// (size = radius, half height of the whole shape), 3 hull, 4 triangle mesh.
    ColliderRec { node: u32, kind: u32, transform: [f32; 16], center: [f32; 3], size: [f32; 3],
        first_point: u32, point_count: u32, first_index: u32, index_count: u32 }
    /// `kind`: 0 trigger (world box), 1 spawn (min = max = position).
    VolumeRec { name: u32, node: u32, kind: u32, min: [f32; 3], max: [f32; 3] }
    /// `material`: 0 unset, 1 glass, 2 wood, 3 concrete, 4 brick, 5 ceramic. `event` is a name or NONE.
    BreakRec { node: u32, material: u32, threshold: f32, pieces: u32, anchor: u32, event: u32,
        first_piece: u32, inside: u32 }
    /// Coordinates in metres in the orthonormal node frame. Inertia is column major about center.
    PieceRec { first_mesh:u32, mesh_count:u32, first_hull:u32,hull_count:u32,
        center:[f32;3], volume:f32, mass:f32, inertia:[f32;9], radius:f32, hull_error:f32,
        neighbours:u32, particle_only:u32 }
    /// One joint of a skin; joints of one skin are consecutive. Vertex joint ids count from
    /// the skin's first entry.
    JointRec { skin: u32, node: u32, inverse_bind: [f32; 16] }
    /// `path`: 0 translation, 1 rotation, 2 scale. `step`: 1 holds, 0 interpolates.
    ChannelRec { clip: u32, clip_name: u32, node: u32, path: u32, step: u32, first_time: u32, count: u32,
        first_value: u32 }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub names: Vec<String>,
    /// `Vertex` layout, 24 bytes each.
    pub vertices: Vec<u8>,
    /// 8 bytes per skinned vertex: 4 joint ids, 4 weights summing to 255.
    pub skin_vertices: Vec<u8>,
    /// u32 each.
    pub indices: Vec<u8>,
    pub meshes: Vec<MeshRec>,
    pub textures: Vec<TextureRec>,
    pub texture_data: Vec<u8>,
    pub materials: Vec<MaterialRec>,
    pub nodes: Vec<NodeRec>,
    pub instances: Vec<InstanceRec>,
    pub colliders: Vec<ColliderRec>,
    pub points: Vec<[f32; 3]>,
    pub collider_indices: Vec<u32>,
    pub volumes: Vec<VolumeRec>,
    pub breakables: Vec<BreakRec>,
    pub joints: Vec<JointRec>,
    pub channels: Vec<ChannelRec>,
    /// Key times and values of all channels.
    pub anim: Vec<f32>,
    pub pieces: Vec<PieceRec>,
    pub hulls: Vec<[f32; 3]>,
    pub lighting: Vec<ZoneRec>,
    pub light_data: Vec<u32>,
}

/// IEEE CRC-32, eight bytes at a time.
pub fn crc32(data: &[u8]) -> u32 {
    const T: [[u32; 256]; 8] = {
        let mut t = [[0u32; 256]; 8];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                k += 1;
            }
            t[0][i] = c;
            i += 1;
        }
        let mut i = 0;
        while i < 256 {
            let mut k = 1;
            while k < 8 {
                t[k][i] = t[0][(t[k - 1][i] & 0xFF) as usize] ^ (t[k - 1][i] >> 8);
                k += 1;
            }
            i += 1;
        }
        t
    };
    let (blocks, rest) = data.as_chunks::<8>();
    let mut c = !0u32;
    for b in blocks {
        let v = u64::from_le_bytes(*b) ^ u64::from(c);
        c = (0..8).fold(0, |a, k| a ^ T[7 - k][(v >> (k * 8)) as usize & 0xFF]);
    }
    !rest.iter().fold(c, |c, &b| T[0][((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8))
}

fn words<T: Word>(list: &[T]) -> (u32, Vec<u8>) {
    let mut out = Vec::with_capacity(list.len() * T::BYTES);
    list.iter().for_each(|v| v.put(&mut out));
    (list.len() as u32, out)
}

fn corrupt(what: impl Into<String>, measured: impl Into<String>, limit: impl Into<String>) -> AngineError {
    AngineError::new(error::PACKAGE_CORRUPT, what, measured, limit)
}

fn read_words<T: Word>(data: &[u8], count: usize, section: &str) -> Result<Vec<T>, AngineError> {
    if count.checked_mul(T::BYTES) != Some(data.len()) {
        return Err(corrupt(section, format!("{} bytes", data.len()), format!("{count} x {}", T::BYTES)));
    }
    let mut b = data;
    let out: Vec<T> = (0..count).map(|_| T::get(&mut b)).collect();
    if out.iter().all(Word::finite) { Ok(out) } else { Err(corrupt(section, "a non-finite number", "finite numbers")) }
}

/// Bytes of one mip of a BC texture.
pub fn mip_bytes(format: u32, width: u32, height: u32) -> u64 {
    u64::from(width.div_ceil(4)) * u64::from(height.div_ceil(4)) * if format == 1 { 8 } else { 16 }
}

impl PieceRec {
    pub(crate) fn valid_physics(&self) -> bool {
        let m = glam::DMat3::from_cols_array(&self.inertia.map(f64::from));
        self.finite()
            && self.volume > 0.
            && self.mass > 0.
            && self.radius > 0.
            && self.hull_error >= 0.
            && self.particle_only == u32::from(self.radius < 0.03)
            && m == m.transpose()
            && m.x_axis.x > 0.
            && m.x_axis.x * m.y_axis.y > m.x_axis.y.powi(2)
            && m.determinant() > 0.
    }
}

impl Package {
    /// Index of `name`, adding it if new.
    pub(crate) fn intern(&mut self, name: &str) -> u32 {
        match self.names.iter().position(|n| n == name) {
            Some(i) => i as u32,
            None => {
                self.names.push(name.to_owned());
                self.names.len() as u32 - 1
            }
        }
    }

    pub fn name(&self, i: u32) -> &str {
        self.names.get(i as usize).map_or("", String::as_str)
    }

    /// Vertices of one mesh, ready for `Renderer::create_mesh`.
    pub fn mesh_vertices(&self, m: &MeshRec) -> Vec<Vertex> {
        let range = m.first_vertex as usize * 24..(m.first_vertex + m.vertex_count) as usize * 24;
        self.vertices[range]
            .as_chunks::<24>()
            .0
            .iter()
            .map(|c| {
                let u = |i: usize| u16::from_le_bytes([c[i], c[i + 1]]);
                let f = |i: usize| f32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]);
                Vertex {
                    pos: [f(0), f(4), f(8)],
                    normal: [c[12] as i8, c[13] as i8, c[14] as i8, c[15] as i8],
                    uv: [u(16), u(18)],
                    uv2: [u(20), u(22)],
                }
            })
            .collect()
    }

    pub fn mesh_indices(&self, m: &MeshRec) -> Vec<u32> {
        let range = m.first_index as usize * 4..(m.first_index + m.index_count) as usize * 4;
        self.indices[range].as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut names = Vec::new();
        for n in &self.names {
            (n.len() as u32).put(&mut names);
            names.extend(n.bytes());
        }
        let blob = |b: &[u8], size: usize| ((b.len() / size) as u32, b.to_vec());
        let skins = self.joints.last().map_or(0, |j| j.skin + 1);
        let clips = self.channels.last().map_or(0, |c| c.clip + 1);
        let sections: [(u32, Vec<u8>); SECTIONS] = [
            (self.names.len() as u32, names),
            blob(&self.vertices, 24),
            blob(&self.skin_vertices, 8),
            blob(&self.indices, 4),
            words(&self.meshes),
            words(&self.textures),
            blob(&self.texture_data, 1),
            words(&self.materials),
            words(&self.nodes),
            words(&self.instances),
            words(&self.colliders),
            words(&self.points),
            words(&self.collider_indices),
            words(&self.volumes),
            words(&self.breakables),
            (skins, words(&self.joints).1),
            (clips, words(&self.channels).1),
            words(&self.anim),
            words(&self.pieces),
            words(&self.hulls),
            words(&self.lighting),
            words(&self.light_data),
        ];
        let mut out = vec![0; (HEADER + SECTIONS * ENTRY).next_multiple_of(ALIGN)];
        let mut table = Vec::with_capacity(SECTIONS * ENTRY);
        for (count, data) in &sections {
            crc32(data).put(&mut table);
            count.put(&mut table);
            table.extend((out.len() as u64).to_le_bytes());
            table.extend((data.len() as u64).to_le_bytes());
            out.extend_from_slice(data);
            out.resize(out.len().next_multiple_of(ALIGN), 0);
        }
        let mut head = MAGIC.to_vec();
        VERSION.put(&mut head);
        (SECTIONS as u32).put(&mut head);
        head.extend((out.len() as u64).to_le_bytes());
        crc32(&table).put(&mut head);
        0u32.put(&mut head);
        out[..HEADER].copy_from_slice(&head);
        out[HEADER..HEADER + table.len()].copy_from_slice(&table);
        out
    }

    /// Checks every offset, size and reference. Never panics on bad input and never allocates
    /// more than a small multiple of `file`.
    pub fn from_bytes(file: &[u8]) -> Result<Package, AngineError> {
        let limit = |m: String, l: &str| corrupt("header", m, l);
        if file.len() > MAX_FILE {
            return Err(AngineError::new(
                error::PACKAGE_LIMIT,
                "package",
                format!("{} bytes", file.len()),
                format!("{MAX_FILE}"),
            ));
        }
        if file.len() < HEADER + SECTIONS * ENTRY || file[..8] != MAGIC {
            return Err(limit(format!("{} bytes", file.len()), "an ANGPAK01 package"));
        }
        let mut h = &file[8..HEADER];
        let (version, count) = (u32::get(&mut h), u32::get(&mut h));
        if version != VERSION {
            return Err(AngineError::new(
                error::PACKAGE_VERSION,
                "package",
                format!("version {version}"),
                format!("{VERSION}"),
            ));
        }
        let length = u64::from_le_bytes(take(&mut h));
        let (table_crc, zero) = (u32::get(&mut h), u32::get(&mut h));
        let table = &file[HEADER..HEADER + SECTIONS * ENTRY];
        if count as usize != SECTIONS || length != file.len() as u64 || zero != 0 || table_crc != crc32(table) {
            return Err(limit(
                format!("sections {count}, length {length}"),
                "matching length, count and table checksum",
            ));
        }
        let mut t = table;
        let mut next = (HEADER + SECTIONS * ENTRY).next_multiple_of(ALIGN);
        if file.get(HEADER + SECTIONS * ENTRY..next).is_none_or(|p| p.iter().any(|&b| b != 0)) {
            return Err(limit("bad padding".into(), "zero padding"));
        }
        let mut data: [(usize, &[u8]); SECTIONS] = [(0, &[]); SECTIONS];
        for (i, slot) in data.iter_mut().enumerate() {
            let (crc, count) = (u32::get(&mut t), u32::get(&mut t));
            let (offset, len) = (u64::from_le_bytes(take(&mut t)), u64::from_le_bytes(take(&mut t)));
            let bad = |m: String| corrupt(SECTION[i], m, "a section inside the file");
            let end = usize::try_from(len).ok().and_then(|l| next.checked_add(l));
            let Some(end) = end.filter(|&e| offset == next as u64 && e <= file.len()) else {
                return Err(bad(format!("offset {offset}, length {len}")));
            };
            let bytes = &file[next..end];
            let padded = end.next_multiple_of(ALIGN);
            if crc32(bytes) != crc || file.get(end..padded).is_none_or(|p| p.iter().any(|&b| b != 0)) {
                return Err(bad("checksum or padding".into()));
            }
            *slot = (count as usize, bytes);
            next = padded;
        }
        if next != file.len() {
            return Err(limit("trailing bytes".into(), "nothing after the last section"));
        }

        let blob = |i: usize, size: usize| {
            let (count, bytes) = data[i];
            if count.checked_mul(size) == Some(bytes.len()) {
                Ok(bytes.to_vec())
            } else {
                Err(corrupt(SECTION[i], format!("{} bytes", bytes.len()), format!("{count} x {size}")))
            }
        };
        fn table_of<T: Word>(data: &[(usize, &[u8])], i: usize) -> Result<Vec<T>, AngineError> {
            read_words(data[i].1, data[i].0, SECTION[i])
        }
        // Skins and clips store how many they are, their records are counted from the length.
        fn grouped<T: Word>(data: &[(usize, &[u8])], i: usize) -> Result<Vec<T>, AngineError> {
            read_words(data[i].1, data[i].1.len() / T::BYTES, SECTION[i])
        }

        let mut names = Vec::new();
        let mut rest = data[0].1;
        if data[0].0 > MAX_NAMES {
            return Err(corrupt("names", format!("{} names", data[0].0), format!("{MAX_NAMES}")));
        }
        for _ in 0..data[0].0 {
            let text =
                rest.split_first_chunk::<4>().and_then(|(n, r)| r.split_at_checked(u32::from_le_bytes(*n) as usize));
            let Some((text, r)) = text else {
                return Err(corrupt("names", "a name past the end", "names inside the section"));
            };
            names.push(String::from_utf8(text.to_vec()).map_err(|_| corrupt("names", "bad UTF-8", "UTF-8"))?);
            rest = r;
        }
        if !rest.is_empty() {
            return Err(corrupt("names", "trailing bytes", "exactly the counted names"));
        }
        let p = Package {
            names,
            vertices: blob(1, 24)?,
            skin_vertices: blob(2, 8)?,
            indices: blob(3, 4)?,
            meshes: table_of(&data, 4)?,
            textures: table_of(&data, 5)?,
            texture_data: blob(6, 1)?,
            materials: table_of(&data, 7)?,
            nodes: table_of(&data, 8)?,
            instances: table_of(&data, 9)?,
            colliders: table_of(&data, 10)?,
            points: table_of(&data, 11)?,
            collider_indices: table_of(&data, 12)?,
            volumes: table_of(&data, 13)?,
            breakables: table_of(&data, 14)?,
            joints: grouped(&data, 15)?,
            channels: grouped(&data, 16)?,
            anim: table_of(&data, 17)?,
            pieces: table_of(&data, 18)?,
            hulls: table_of(&data, 19)?,
            lighting: table_of(&data, 20)?,
            light_data: table_of(&data, 21)?,
        };
        if p.joints.last().map_or(0, |j| u64::from(j.skin) + 1) != data[15].0 as u64
            || p.channels.last().map_or(0, |c| u64::from(c.clip) + 1) != data[16].0 as u64
        {
            return Err(corrupt("skins/clips", "count differs from the records", "matching counts"));
        }
        p.validate()?;
        Ok(p)
    }

    /// Cross references between sections.
    fn validate(&self) -> Result<(), AngineError> {
        let check = |ok: bool, section: &str, i: usize| {
            if ok { Ok(()) } else { Err(corrupt(section, format!("record {i} points outside"), "references in range")) }
        };
        check(lighting::valid(self), "lighting", 0)?;
        let within = |first: u32, count: u32, len: usize| u64::from(first) + u64::from(count) <= len as u64;
        let name = |n: u32| (n as usize) < self.names.len();
        let opt = |n: u32, len: usize| n == NONE || (n as usize) < len;
        for (i, p) in self.vertices.as_chunks::<24>().0.iter().enumerate() {
            let finite =
                (0..3).all(|k| f32::from_le_bytes([p[k * 4], p[k * 4 + 1], p[k * 4 + 2], p[k * 4 + 3]]).is_finite());
            check(finite, "vertices", i)?;
        }
        // Skins are numbered 0, 1, 2 with their joints together.
        let mut skin_sizes: Vec<usize> = Vec::new();
        for (i, j) in self.joints.iter().enumerate() {
            check((j.node as usize) < self.nodes.len(), "skins", i)?;
            if j.skin as usize == skin_sizes.len() {
                skin_sizes.push(1);
            } else {
                check(j.skin as usize + 1 == skin_sizes.len(), "skins", i)?;
                skin_sizes[j.skin as usize] += 1;
            }
        }
        // Mesh ranges are back to back, so checking all of them is linear in the file size.
        let (mut vertex, mut index, mut skinned) = (0u64, 0u64, 0u64);
        for (i, m) in self.meshes.iter().enumerate() {
            let ok = name(m.name)
                && u64::from(m.first_vertex) == vertex
                && u64::from(m.first_index) == index
                && within(m.first_vertex, m.vertex_count, self.vertices.len() / 24)
                && within(m.first_index, m.index_count, self.indices.len() / 4)
                && m.index_count % 3 == 0
                && opt(m.material, self.materials.len())
                && opt(m.skin, skin_sizes.len());
            check(ok, "meshes", i)?;
            vertex += u64::from(m.vertex_count);
            index += u64::from(m.index_count);
            check(self.mesh_indices(m).iter().all(|&x| x < m.vertex_count), "indices", i)?;
            if m.skin != NONE {
                check(
                    u64::from(m.first_skin) == skinned
                        && within(m.first_skin, m.vertex_count, self.skin_vertices.len() / 8),
                    "meshes",
                    i,
                )?;
                skinned += u64::from(m.vertex_count);
                let bytes =
                    &self.skin_vertices[m.first_skin as usize * 8..(m.first_skin + m.vertex_count) as usize * 8];
                let joints = skin_sizes[m.skin as usize];
                check(
                    bytes.as_chunks::<8>().0.iter().all(|v| v[..4].iter().all(|&j| usize::from(j) < joints)),
                    "skin_vertices",
                    i,
                )?;
            }
        }
        // Texture data is packed back to back.
        let mut end = 0u64;
        for (i, t) in self.textures.iter().enumerate() {
            let sized = |v: u32| v.is_power_of_two() && v <= 4096;
            let ok = name(t.name) && matches!(t.format, 1 | 3 | 5) && sized(t.width) && sized(t.height);
            check(ok && t.mips >= 1 && t.mips <= t.width.max(t.height).ilog2() + 1, "textures", i)?;
            let len: u64 =
                (0..t.mips).map(|l| mip_bytes(t.format, (t.width >> l).max(1), (t.height >> l).max(1))).sum();
            check(u64::from(t.offset) == end && u64::from(t.len) == len, "textures", i)?;
            end += len;
        }
        check(end == self.texture_data.len() as u64, "texture_data", 0)?;
        let textures = self.textures.len();
        for (i, m) in self.materials.iter().enumerate() {
            check(
                name(m.name) && opt(m.base, textures) && opt(m.normal, textures) && opt(m.emissive_map, textures),
                "materials",
                i,
            )?;
        }
        for (i, n) in self.nodes.iter().enumerate() {
            check(name(n.name) && (n.parent == NONE || (n.parent as usize) < i), "nodes", i)?;
        }
        let node = |n: u32| (n as usize) < self.nodes.len();
        for (i, x) in self.instances.iter().enumerate() {
            check(node(x.node) && (x.mesh as usize) < self.meshes.len() && name(x.zone), "instances", i)?;
        }
        let (mut point, mut local_index) = (0u64, 0u64);
        for (i, c) in self.colliders.iter().enumerate() {
            let ok = node(c.node)
                && u64::from(c.first_point) == point
                && u64::from(c.first_index) == local_index
                && c.kind <= 4
                && within(c.first_point, c.point_count, self.points.len())
                && within(c.first_index, c.index_count, self.collider_indices.len());
            check(ok, "colliders", i)?;
            point += u64::from(c.point_count);
            local_index += u64::from(c.index_count);
            let local = &self.collider_indices[c.first_index as usize..(c.first_index + c.index_count) as usize];
            check(local.iter().all(|&x| x < c.point_count), "collider_indices", i)?;
        }
        for (i, v) in self.volumes.iter().enumerate() {
            check(name(v.name) && node(v.node) && v.kind <= 1, "volumes", i)?;
        }
        let (mut piece, mut hull) = (0, 0);
        let mut mesh = self.pieces.first().map_or(self.meshes.len(), |p| p.first_mesh as usize);
        for (i, b) in self.breakables.iter().enumerate() {
            check(
                node(b.node)
                    && b.material <= 5
                    && opt(b.event, self.names.len())
                    && b.threshold >= 0.
                    && (b.inside as usize) < self.materials.len()
                    && (2..=32).contains(&b.pieces)
                    && b.first_piece as usize == piece
                    && within(b.first_piece, b.pieces, self.pieces.len()),
                "breakables",
                i,
            )?;
            let mask = u32::MAX >> (32 - b.pieces);
            check(b.anchor & !mask == 0, "anchors", i)?;
            let group = &self.pieces[piece..piece + b.pieces as usize];
            let mut triangles = 0u64;
            for (j, p) in group.iter().enumerate() {
                check(
                    p.valid_physics()
                        && p.neighbours & (!mask | 1 << j) == 0
                        && group.iter().enumerate().all(|(k, q)| p.neighbours >> k & 1 == q.neighbours >> j & 1)
                        && (4..=32).contains(&p.hull_count)
                        && p.first_hull as usize == hull
                        && within(p.first_hull, p.hull_count, self.hulls.len())
                        && (1..=3).contains(&p.mesh_count)
                        && p.first_mesh as usize == mesh
                        && within(p.first_mesh, p.mesh_count, self.meshes.len()),
                    "pieces",
                    piece,
                )?;
                for m in &self.meshes[mesh..mesh + p.mesh_count as usize] {
                    check(m.skin == NONE && m.index_count >= 3, "piece meshes", mesh)?;
                    triangles += u64::from(m.index_count / 3);
                }
                mesh += p.mesh_count as usize;
                hull += p.hull_count as usize;
                piece += 1;
            }
            check(triangles <= crate::fracture::MAX_TRIANGLES as u64, "piece triangles", i)?;
        }
        check(piece == self.pieces.len() && hull == self.hulls.len() && mesh == self.meshes.len(), "pieces", piece)?;
        let mut clip = 0;
        for (i, c) in self.channels.iter().enumerate() {
            check(c.clip == clip || c.clip == clip + 1 && i > 0, "clips", i)?;
            clip = c.clip;
            let width = if c.path == 1 { 4 } else { 3 };
            let ok = name(c.clip_name)
                && node(c.node)
                && c.path <= 2
                && within(c.first_time, c.count, self.anim.len())
                && c.count.checked_mul(width).is_some_and(|n| within(c.first_value, n, self.anim.len()));
            check(ok, "clips", i)?;
        }
        Ok(())
    }

    /// Writes to a temporary file next to `path`, then renames. Returns the size.
    pub fn save(&self, path: &Path) -> Result<usize, AngineError> {
        let bytes = self.to_bytes();
        let fail = |e: std::io::Error| {
            AngineError::new(error::PACKAGE_WRITE, path.display().to_string(), e.to_string(), "a writable path")
        };
        if bytes.len() > MAX_FILE {
            return Err(AngineError::new(
                error::PACKAGE_LIMIT,
                path.display().to_string(),
                format!("{} bytes", bytes.len()),
                format!("{MAX_FILE}"),
            ));
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(format!(".tmp{}", std::process::id()));
        let tmp = Path::new(&tmp);
        let written = fs::File::create(tmp)
            .and_then(|mut f| f.write_all(&bytes).and_then(|()| f.sync_all()))
            .and_then(|()| fs::rename(tmp, path));
        if let Err(e) = written {
            let _ = fs::remove_file(tmp);
            return Err(fail(e));
        }
        Ok(bytes.len())
    }

    pub fn load(path: &Path) -> Result<Package, AngineError> {
        let fail = |e: std::io::Error| {
            AngineError::new(
                error::PACK_INPUT_UNREADABLE,
                path.display().to_string(),
                e.to_string(),
                "a readable package",
            )
        };
        let size = fs::metadata(path).map_err(fail)?.len();
        if size > MAX_FILE as u64 {
            return Err(AngineError::new(
                error::PACKAGE_LIMIT,
                path.display().to_string(),
                format!("{size} bytes"),
                format!("{MAX_FILE}"),
            ));
        }
        let mut p = Package::from_bytes(&fs::read(path).map_err(fail)?);
        if let Err(e) = &mut p {
            e.subject = format!("{}: {}", path.display(), e.subject);
        }
        p
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc32_check_value() {
        assert_eq!(super::crc32(b"123456789"), 0xCBF4_3926);
    }
}
