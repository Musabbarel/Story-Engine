//! Meshes, texture arrays and materials behind generational handles (`core::pool`).

use std::ops::Range;

use ash::{Device, vk};
use glam::{Vec2, Vec3};

use crate::anim::MAX_BONES;
use crate::core::error::{self, EngineError};
use crate::core::pool::{Handle, Pool, WhenFull};
use crate::render::RenderConfig;
use crate::render::alloc::{
    GpuAllocator, GpuBuffer, GpuImage, ImageDesc, MemoryKind, RangeAllocator, Staging, as_bytes,
};
use crate::render::context::VkContext;
use crate::render::light::{MAX_LIGHTMAP_LAYERS, MAX_LIGHTMAP_PAGES, from_rgb9e5, rgb9e5};
use crate::render::material::{GpuMaterial, Material, MaterialDesc, Mirror, Texture};

/// Compact 24-byte vertex layout:
/// - `pos`: 12B (`R32G32B32_SFLOAT`, offset 0)
/// - `normal`: 4B (`R8G8B8A8_SNORM`, offset 12)
/// - `uv`: 4B (`R16G16_SFLOAT` IEEE f16, offset 16 — supports tiled UVs outside 0..1)
/// - `uv2`: 4B (`R16G16_UNORM`, offset 20 — lightmap UV2 in 0..1)
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [i8; 4],
    pub uv: [u16; 2],
    pub uv2: [u16; 2],
}

const _: () = assert!(size_of::<Vertex>() == 24);

impl Vertex {
    pub fn new(pos: Vec3, normal: Vec3, uv: Vec2, uv2: Vec2) -> Self {
        let n = normal.normalize_or_zero();
        let snorm = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8;
        let unorm16 = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
        Self {
            pos: pos.to_array(),
            normal: [snorm(n.x), snorm(n.y), snorm(n.z), 0],
            uv: [f32_to_f16(uv.x), f32_to_f16(uv.y)],
            uv2: [unorm16(uv2.x), unorm16(uv2.y)],
        }
    }
}

/// Converts IEEE 754 `f32` to IEEE 754 binary16 (`f16`) bits, clamping finite overflow to max finite f16.
fn f32_to_f16(val: f32) -> u16 {
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let mant = bits & 0x007F_FFFF;

    if exp == 0xFF {
        // Inf or NaN
        return if mant != 0 { sign | 0x7E00 } else { sign | 0x7C00 };
    }
    let new_exp = exp - 127 + 15;
    if new_exp >= 31 {
        // Clamp finite overflow to largest finite f16 (65504.0) so UV math never turns into Inf/NaN.
        return sign | 0x7BFF;
    }
    if new_exp <= 0 {
        if new_exp < -10 {
            return sign;
        }
        let full_mant = mant | 0x0080_0000;
        let shift = (14 - new_exp) as u32;
        let half_mant = (full_mant >> shift) + ((full_mant >> (shift - 1)) & 1);
        return sign | (half_mant as u16);
    }
    let rounded = mant + 0x0000_0FFF + ((mant >> 13) & 1);
    if (rounded & 0x0080_0000) != 0 {
        let inc_exp = new_exp + 1;
        if inc_exp >= 31 {
            return sign | 0x7BFF;
        }
        sign | ((inc_exp as u16) << 10)
    } else {
        sign | ((new_exp as u16) << 10) | ((rounded >> 13) as u16)
    }
}

/// Converts IEEE 754 binary16 (`f16`) bits back to `f32`.
#[cfg(test)]
fn f16_to_f32(half: u16) -> f32 {
    let sign = ((half & 0x8000) as u32) << 16;
    let exp = ((half >> 10) & 0x1F) as u32;
    let mant = (half & 0x03FF) as u32;
    let bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let mut m = mant;
            let mut e = 127u32 - 14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03FF;
            sign | (e << 23) | (m << 13)
        }
    } else if exp == 31 {
        sign | 0x7F80_0000 | (mant << 13)
    } else {
        sign | ((exp + 127 - 15) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

/// Bones that move a vertex, and how much. Unused places have weight 0.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkinVertex {
    /// Positions in the skeleton.
    pub joints: [u8; 4],
    /// Sum 255.
    pub weights: [u8; 4],
}

/// Everything a mesh can have; `Renderer::create_mesh` covers the common case.
/// Use as `MeshDesc { vertices, indices, ..Default::default() }`.
#[derive(Clone, Copy, Default)]
pub struct MeshDesc<'a> {
    pub vertices: &'a [Vertex],
    pub indices: &'a [u32],
    /// Coarse version over the same vertices, drawn when the object is small on screen; usually
    /// `coarse_indices(vertices, indices)`. Empty = none.
    pub low_indices: &'a [u32],
    /// One per vertex for a mesh that bends with a skeleton. Empty = rigid.
    pub skin: &'a [SkinVertex],
}

pub struct Mesh {
    pub(crate) first_vertex: u32,
    vertex_count: u32,
    pub(crate) first_index: u32,
    pub(crate) index_count: u32,
    /// The coarse level follows the full one in the index buffer. 0 = there is none.
    pub(crate) low_count: u32,
    pub(crate) skin: Option<MeshSkin>,
    pub(crate) sort_id: u16,
    pub(crate) sphere_center: Vec3,
    pub(crate) sphere_radius: f32,
    pub(crate) box_min: Vec3,
    pub(crate) box_max: Vec3,
    /// For mirrors.
    pub(crate) facings: [Facing; 3],
}

pub(crate) struct MeshSkin {
    pub first: u32,
    /// Box around the vertices of each joint, in the pose the mesh was made in. Unused joints have none.
    pub boxes: Vec<Option<(Vec3, Vec3)>>,
}

impl Mesh {
    /// Checks the data. Places in the shared buffers count from 0.
    pub(crate) fn new(d: &MeshDesc<'_>) -> Result<Self, EngineError> {
        let bad = |what: &str, measured: String, limit: String| {
            Err(EngineError::new(error::INVALID_MESH_DATA, what, measured, limit))
        };
        let MeshDesc { vertices, indices, low_indices, skin } = *d;
        let whole = indices.len() >= 3 && indices.len().is_multiple_of(3) && low_indices.len().is_multiple_of(3);
        if vertices.is_empty() || !whole {
            let measured = format!("vertices={}, indices={}", vertices.len(), indices.len());
            return bad("create_mesh", measured, "vertices >= 1, indices >= 3 and divisible by 3".into());
        }
        let count = vertices.len() as u32;
        if let Some(i) = indices.iter().chain(low_indices).find(|&&i| i >= count) {
            return bad("create_mesh index out of bounds", format!("index {i}"), format!("< {count}"));
        }
        let mut boxes = Vec::new();
        if !skin.is_empty() {
            if skin.len() != vertices.len() {
                return bad("create_mesh skin", format!("{} skin vertices", skin.len()), format!("{count}"));
            }
            for (i, (v, s)) in vertices.iter().zip(skin).enumerate() {
                let sum: u32 = s.weights.iter().map(|&w| u32::from(w)).sum();
                if sum != 255 {
                    return bad("create_mesh skin", format!("vertex {i} has weight {sum}"), "a sum of 255".into());
                }
                let p = Vec3::from_array(v.pos);
                for (&j, _) in s.joints.iter().zip(s.weights).filter(|(_, w)| *w > 0) {
                    let j = usize::from(j);
                    if j >= MAX_BONES {
                        return bad("create_mesh skin", format!("vertex {i}: bone {j}"), format!("< {MAX_BONES}"));
                    }
                    if boxes.len() <= j {
                        boxes.resize(j + 1, None);
                    }
                    let (min, max) = boxes[j].get_or_insert((p, p));
                    (*min, *max) = (min.min(p), max.max(p));
                }
            }
        }
        let (box_min, box_max, sphere_radius) = bounds(vertices);
        Ok(Self {
            first_vertex: 0,
            vertex_count: count,
            first_index: 0,
            index_count: indices.len() as u32,
            low_count: low_indices.len() as u32,
            skin: (!skin.is_empty()).then_some(MeshSkin { first: 0, boxes }),
            sort_id: 0,
            sphere_center: (box_min + box_max) * 0.5,
            sphere_radius,
            box_min,
            box_max,
            facings: facings(vertices, indices),
        })
    }
}

pub type MeshHandle = Handle<Mesh>;

/// A side of a mesh, and the one opposite.
#[derive(Clone, Copy)]
pub(crate) struct Facing {
    /// Cross product of two sides of the largest triangle there.
    pub area: Vec3,
    /// How far the mesh reaches along the normal.
    pub low: f32,
    pub high: f32,
}

/// The three largest: which one is the surface can depend on the scale of an object, as in a flat box made of a cube.
fn facings(vertices: &[Vertex], indices: &[u32]) -> [Facing; 3] {
    let at = |i: u32| Vec3::from_array(vertices[i as usize].pos);
    let mut found = [Vec3::ZERO; 3];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(at);
        let n = (b - a).cross(c - a);
        let parallel = |m: &Vec3| n.dot(*m).abs() > 0.9999 * n.length() * m.length();
        let smallest = |a: &usize, b: &usize| found[*a].length_squared().total_cmp(&found[*b].length_squared());
        let place = found
            .iter()
            .position(|m| *m != Vec3::ZERO && parallel(m))
            .unwrap_or_else(|| (0..3).min_by(smallest).expect("three places"));
        if n.length_squared() > found[place].length_squared() * 1.0001 {
            found[place] = n;
        }
    }
    found.map(|area| {
        let n = area.normalize_or_zero();
        let along = || vertices.iter().map(|v| n.dot(Vec3::from_array(v.pos)));
        Facing { area, low: along().fold(f32::INFINITY, f32::min), high: along().fold(f32::NEG_INFINITY, f32::max) }
    })
}

/// Bounding box, and the radius of a sphere around its center that holds all vertices.
pub(crate) fn bounds(vertices: &[Vertex]) -> (Vec3, Vec3, f32) {
    let points = || vertices.iter().map(|v| Vec3::from_array(v.pos));
    let min = points().fold(Vec3::INFINITY, Vec3::min);
    let max = points().fold(Vec3::NEG_INFINITY, Vec3::max);
    let center = (min + max) * 0.5;
    (min, max, points().map(|p| p.distance_squared(center)).fold(0.0, f32::max).sqrt())
}

pub struct TextureArrayDesc<'a> {
    pub width: u32,
    pub height: u32,
    pub data: TextureData<'a>,
    /// `true` for colors, `false` for data: normal maps and flow maps.
    pub srgb: bool,
}

pub enum TextureData<'a> {
    /// Tightly packed pixels: `layers` contiguous slices of `width * height * 4` bytes.
    Rgba8 { layers: u32, pixels: &'a [u8], generate_mips: bool },
    /// Block compressed. Each entry of `layers` is one layer: its mips one after the other, largest first.
    Blocks { format: BlockFormat, mips: u32, layers: &'a [&'a [u8]] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockFormat {
    /// Opaque color, 8 bytes per 4x4 pixels.
    Bc1,
    /// Color with alpha, 16 bytes per 4x4 pixels.
    Bc3,
    /// X and Y of a normal map, 16 bytes per 4x4 pixels. Not a color: needs `srgb: false`.
    Bc5,
}

impl BlockFormat {
    /// Bytes of one mip of the given size.
    pub fn mip_bytes(self, width: u32, height: u32) -> usize {
        let block = if self == Self::Bc1 { 8 } else { 16 };
        width.div_ceil(4) as usize * height.div_ceil(4) as usize * block
    }
}

pub struct TextureArray {
    image: GpuImage,
    /// Position in the shader's texture list. 0 is the built-in white pixel.
    slot: u16,
}

pub type TextureArrayHandle = Handle<TextureArray>;
pub type MaterialHandle = Handle<Material>;

/// Baked light of a zone. Texels are `rgb9e5`: the light a surface receives, so that
/// `texture color * lightmap` is what the camera sees.
pub struct LightmapDesc<'a> {
    pub width: u32,
    pub height: u32,
    /// 1 to 8 images per light layer. A `Baked::Lightmap` item picks one.
    pub pages: u32,
    /// 1 to 3: separately dimmable parts of the light (`Environment::lightmap_intensity`).
    pub layers: u32,
    /// All pages of layer 0, then all pages of layer 1 and so on, rows top to bottom.
    pub color: &'a [u32],
    /// Same order as `color`, texels from `light_direction`. Lets normal maps react to baked light.
    pub direction: Option<&'a [u32]>,
}

pub struct Lightmap {
    pub(crate) color: GpuImage,
    pub(crate) direction: Option<GpuImage>,
    pub(crate) pages: u32,
    pub(crate) layers: u32,
}

/// Any `rgb9e5` image with mips.
pub struct Cubemap(pub(crate) GpuImage);
pub struct SkyTexture(pub(crate) GpuImage);

/// 3D image that maps output colors to graded ones.
pub struct ColorTable(pub(crate) GpuImage);

pub type ColorTableHandle = Handle<ColorTable>;
pub type LightmapHandle = Handle<Lightmap>;
pub type CubemapHandle = Handle<Cubemap>;
pub type SkyTextureHandle = Handle<SkyTexture>;

pub(crate) struct ResourceStore {
    meshes: Pool<Mesh>,
    textures: Pool<TextureArray>,
    materials: Pool<Material>,
    pub lightmaps: Pool<Lightmap>,
    pub cubemaps: Pool<Cubemap>,
    pub skies: Pool<SkyTexture>,
    pub color_tables: Pool<ColorTable>,
    pub vertex_buf: GpuBuffer,
    pub index_buf: GpuBuffer,
    /// `SkinVertex` of all skinned meshes.
    pub skin_buf: GpuBuffer,
    skin_ranges: RangeAllocator,
    vertex_ranges: RangeAllocator,
    index_ranges: RangeAllocator,
    /// `GpuMaterial` by `Material::slot`, always mapped.
    pub material_buf: GpuBuffer,
    free_materials: Vec<u32>,
    /// One view per shader slot; unused slots hold the white pixel.
    pub texture_views: Vec<vk::ImageView>,
    free_texture_slots: Vec<u16>,
    /// Grows with every change of `texture_views`.
    pub textures_version: u64,
    /// Fallbacks for shader inputs that a frame does not use.
    pub white: GpuImage,
    pub black_cube: GpuImage,
    pub black_sky: GpuImage,
    pub black_table: GpuImage,
    custom_shaders: usize,
    /// Materials may be mirrors.
    mirrors: bool,
    next_mesh_id: u16,
}

impl ResourceStore {
    pub fn new(
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        staging: &mut Staging,
        caps: &RenderConfig,
    ) -> Result<Self, EngineError> {
        let vb_bytes = (caps.max_vertices as u64) * (size_of::<Vertex>() as u64);
        let ib_bytes = (caps.max_indices as u64) * (size_of::<u32>() as u64);
        let vertex_buf = allocator.create_buffer(
            &ctx.device,
            vb_bytes.max(24),
            vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryKind::DeviceLocal,
            "shared_vertex_buffer",
        )?;
        let index_buf = allocator.create_buffer(
            &ctx.device,
            ib_bytes.max(12),
            vk::BufferUsageFlags::INDEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryKind::DeviceLocal,
            "shared_index_buffer",
        )?;

        let skin_buf = allocator.create_buffer(
            &ctx.device,
            u64::from(caps.max_skin_vertices.max(1)) * size_of::<SkinVertex>() as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryKind::DeviceLocal,
            "skin vertices",
        )?;
        let material_buf = allocator.create_buffer(
            &ctx.device,
            (caps.max_materials.max(1) * size_of::<GpuMaterial>()) as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            MemoryKind::Upload,
            "materials",
        )?;
        let mut fallback = |label, layers, view_type, format, texel| {
            let desc = ImageDesc { layers, view_type, ..sampled(label, 1, 1, format) };
            create_texture(ctx, allocator, staging, &desc, &vec![texel; layers as usize], None)
        };
        let white = fallback("white", 1, vk::ImageViewType::TYPE_2D_ARRAY, vk::Format::R8G8B8A8_UNORM, !0)?;
        let black_cube = fallback("black cube", 6, vk::ImageViewType::CUBE, HDR_FORMAT, 0)?;
        let black_sky = fallback("black sky", 1, vk::ImageViewType::TYPE_2D, HDR_FORMAT, 0)?;
        let black_table = fallback("black table", 1, vk::ImageViewType::TYPE_3D, vk::Format::R8G8B8A8_UNORM, 0)?;
        let max_tex = caps.max_texture_arrays;

        Ok(Self {
            meshes: Pool::new(caps.max_meshes, WhenFull::Reject),
            textures: Pool::new(max_tex, WhenFull::Reject),
            materials: Pool::new(caps.max_materials, WhenFull::Reject),
            vertex_buf,
            index_buf,
            skin_buf,
            skin_ranges: RangeAllocator::new(caps.max_skin_vertices.into()),
            vertex_ranges: RangeAllocator::new(caps.max_vertices as u64),
            index_ranges: RangeAllocator::new(caps.max_indices as u64),
            lightmaps: Pool::new(caps.max_lightmaps, WhenFull::Reject),
            cubemaps: Pool::new(caps.max_lightmaps, WhenFull::Reject),
            skies: Pool::new(caps.max_lightmaps, WhenFull::Reject),
            color_tables: Pool::new(caps.max_lightmaps, WhenFull::Reject),
            material_buf,
            free_materials: (0..caps.max_materials as u32).rev().collect(),
            texture_views: vec![white.view; max_tex + 1],
            free_texture_slots: (1..=max_tex as u16).rev().collect(),
            textures_version: 0,
            white,
            black_cube,
            black_sky,
            black_table,
            custom_shaders: caps.custom_shaders.len(),
            mirrors: caps.mirror_scale > 0.0,
            next_mesh_id: 0,
        })
    }

    /// Whether so many more texture arrays and materials fit.
    pub fn check_room(&self, textures: usize, materials: usize) -> Result<(), EngineError> {
        for (what, more, free, capacity) in [
            ("texture arrays", textures, self.free_texture_slots.len(), self.textures.stats().capacity),
            ("materials", materials, self.free_materials.len(), self.materials.stats().capacity),
        ] {
            if more > free {
                let measured = format!("{} + {more}", capacity - free);
                return Err(EngineError::new(error::RESOURCE_POOL_FULL, what, measured, capacity.to_string()));
            }
        }
        Ok(())
    }

    /// Makes a filled image known. `check_room` must have been asked.
    pub fn add_texture(&mut self, image: GpuImage) -> TextureArrayHandle {
        let slot = self.free_texture_slots.pop().expect("`check_room` was asked");
        self.texture_views[slot as usize] = image.view;
        self.textures_version += 1;
        self.textures.spawn(TextureArray { image, slot }).expect("as many slots as pool places")
    }

    /// Shows the texture as white from the next frame on.
    pub fn unlist_texture(&mut self, handle: TextureArrayHandle) {
        if let Some(tex) = self.textures.get(handle) {
            self.texture_views[tex.slot as usize] = self.white.view;
            self.textures_version += 1;
        }
    }

    /// Whether the baked light of a level with so many cubemaps fits.
    pub fn check_light_room(&self, cubemaps: usize) -> Result<(), EngineError> {
        let free = |used: usize, capacity: usize| capacity - used;
        for (what, more, free, capacity) in [
            (
                "lightmaps",
                1,
                free(self.lightmaps.len(), self.lightmaps.stats().capacity),
                self.lightmaps.stats().capacity,
            ),
            ("sky textures", 1, free(self.skies.len(), self.skies.stats().capacity), self.skies.stats().capacity),
            (
                "cubemaps",
                cubemaps,
                free(self.cubemaps.len(), self.cubemaps.stats().capacity),
                self.cubemaps.stats().capacity,
            ),
        ] {
            if more > free {
                let measured = format!("{} + {more}", capacity - free);
                return Err(EngineError::new(error::RESOURCE_POOL_FULL, what, measured, capacity.to_string()));
            }
        }
        Ok(())
    }

    // The three below need a GPU that is done with the resource.

    pub fn remove_texture(&mut self, ctx: &VkContext, allocator: &mut GpuAllocator, handle: TextureArrayHandle) {
        self.unlist_texture(handle);
        if let Some(tex) = self.textures.despawn(handle) {
            self.free_texture_slots.push(tex.slot);
            allocator.destroy_image(&ctx.device, &tex.image);
        }
    }

    pub fn remove_material(&mut self, handle: MaterialHandle) {
        if let Some(m) = self.materials.despawn(handle) {
            self.free_materials.push(m.slot);
        }
    }

    pub fn remove_mesh(&mut self, handle: MeshHandle) {
        if let Some(m) = self.meshes.despawn(handle) {
            self.free_mesh(&m);
        }
    }

    pub fn texture_slot(&self, texture: TextureArrayHandle) -> Option<u16> {
        self.textures.get(texture).map(|t| t.slot)
    }

    /// Mesh and material of a draw, or `None` when a handle on the way is stale.
    pub fn lookup(&self, mesh: MeshHandle, material: MaterialHandle) -> Option<(&Mesh, &Material)> {
        let m = self.materials.get(material)?;
        let textures_live = m.textures.iter().flatten().all(|&t| self.textures.contains(t));
        if textures_live { Some((self.meshes.get(mesh)?, m)) } else { None }
    }

    pub fn create_mesh(
        &mut self,
        ctx: &VkContext,
        staging: &mut Staging,
        d: &MeshDesc<'_>,
    ) -> Result<MeshHandle, EngineError> {
        let mut mesh = Mesh::new(d)?;
        self.reserve(std::slice::from_mut(&mut mesh))?;
        // SAFETY: `Vertex`, `u32` and `SkinVertex` have no padding.
        let (vertices, indices, low, skin) =
            unsafe { (as_bytes(d.vertices), as_bytes(d.indices), as_bytes(d.low_indices), as_bytes(d.skin)) };
        let first_skin = mesh.skin.as_ref().map_or(0, |s| u64::from(s.first));
        let uploaded = staging
            .upload_buffer(ctx, self.vertex_buf.raw, u64::from(mesh.first_vertex) * 24, vertices)
            .and_then(|()| staging.upload_buffer(ctx, self.index_buf.raw, u64::from(mesh.first_index) * 4, indices))
            .and_then(|()| {
                let at = u64::from(mesh.first_index + mesh.index_count) * 4;
                staging.upload_buffer(ctx, self.index_buf.raw, at, low)
            })
            .and_then(|()| staging.upload_buffer(ctx, self.skin_buf.raw, first_skin * 8, skin));
        if let Err(e) = uploaded {
            self.free_mesh(&mesh);
            return Err(e);
        }
        Ok(self.add_mesh(mesh))
    }

    /// Finds room for the geometry of new meshes, in one piece each for vertices, indices and skin, and sets
    /// their places. On an error nothing is taken.
    pub fn reserve(&mut self, meshes: &mut [Mesh]) -> Result<(), EngineError> {
        let capacity = self.meshes.stats().capacity;
        if self.meshes.len() + meshes.len() > capacity {
            let measured = format!("{} + {}", self.meshes.len(), meshes.len());
            return Err(EngineError::new(error::RESOURCE_POOL_FULL, "meshes", measured, capacity.to_string()));
        }
        let sum = |count: fn(&Mesh) -> u32| meshes.iter().map(|m| u64::from(count(m))).sum::<u64>();
        let needs = [
            sum(|m| m.vertex_count),
            sum(|m| m.index_count + m.low_count),
            sum(|m| if m.skin.is_some() { m.vertex_count } else { 0 }),
        ];
        let mut ranges = [&mut self.vertex_ranges, &mut self.index_ranges, &mut self.skin_ranges];
        let mut first = [0u32; 3];
        for i in (0..3).filter(|&i| needs[i] > 0) {
            let Some(at) = ranges[i].alloc(needs[i], 1) else {
                let what = ["vertices", "indices", "skin vertices"][i];
                let measured = format!("used {} + request {}", ranges[i].used(), needs[i]);
                let e = EngineError::new(error::GPU_OUT_OF_MEMORY, what, measured, ranges[i].capacity().to_string());
                (0..i).for_each(|k| ranges[k].free(first[k].into(), needs[k]));
                return Err(e);
            };
            first[i] = at as u32;
        }
        for m in meshes {
            (m.first_vertex, m.first_index) = (first[0], first[1]);
            first[0] += m.vertex_count;
            first[1] += m.index_count + m.low_count;
            if let Some(s) = &mut m.skin {
                s.first = first[2];
                first[2] += m.vertex_count;
            }
        }
        Ok(())
    }

    /// Makes a reserved mesh known.
    pub fn add_mesh(&mut self, mut mesh: Mesh) -> MeshHandle {
        mesh.sort_id = self.next_mesh_id;
        self.next_mesh_id = self.next_mesh_id.wrapping_add(1);
        self.meshes.spawn(mesh).expect("`reserve` checked the capacity")
    }

    /// Gives the ranges back. The GPU must not read them any more.
    pub fn free_mesh(&mut self, m: &Mesh) {
        self.vertex_ranges.free(m.first_vertex.into(), m.vertex_count.into());
        self.index_ranges.free(m.first_index.into(), (m.index_count + m.low_count).into());
        if let Some(s) = &m.skin {
            self.skin_ranges.free(s.first.into(), m.vertex_count.into());
        }
    }

    pub fn destroy_mesh(&mut self, ctx: &VkContext, handle: MeshHandle) -> Result<bool, EngineError> {
        if !self.meshes.contains(handle) {
            return Ok(false);
        }
        // The next mesh may be written to this range while a frame in flight still reads it.
        ctx.wait_idle()?;
        self.remove_mesh(handle);
        Ok(true)
    }

    pub fn create_texture_array(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        staging: &mut Staging,
        desc: &TextureArrayDesc<'_>,
    ) -> Result<TextureArrayHandle, EngineError> {
        self.check_room(1, 0)?;
        let image = match desc.data {
            TextureData::Rgba8 { layers, pixels, generate_mips } => {
                create_rgba8(ctx, allocator, staging, desc, layers, pixels, generate_mips)
            }
            TextureData::Blocks { format, mips, layers } => {
                create_blocks(ctx, allocator, staging, desc, format, mips, layers)
            }
        }?;
        Ok(self.add_texture(image))
    }

    pub fn destroy_texture_array(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        handle: TextureArrayHandle,
    ) -> Result<bool, EngineError> {
        if !self.textures.contains(handle) {
            return Ok(false);
        }
        ctx.wait_idle()?;
        self.remove_texture(ctx, allocator, handle);
        Ok(true)
    }

    pub fn create_material(&mut self, desc: &MaterialDesc) -> Result<MaterialHandle, EngineError> {
        let bad = |what: String, limit: String| {
            Err(EngineError::new(error::INVALID_MATERIAL, "create_material", what, limit))
        };
        let resolve = |t: Texture, linear: bool| {
            let Some(array) = self.textures.get(t.array) else {
                return bad("stale TextureArrayHandle".into(), "a live one".into());
            };
            if t.layer >= array.image.layers {
                return bad(format!("texture layer {}", t.layer), format!("below {}", array.image.layers));
            }
            let srgb = [vk::Format::R8G8B8A8_SRGB, vk::Format::BC1_RGB_SRGB_BLOCK, vk::Format::BC3_SRGB_BLOCK];
            if linear && srgb.contains(&array.image.format) {
                return bad("normal or flow map in an sRGB array".into(), "an array with srgb: false".into());
            }
            Ok(u32::from(array.slot) << 16 | t.layer)
        };
        self.check_room(0, 1)?;
        let slot = *self.free_materials.last().expect("`check_room` was asked");
        let (material, gpu) = desc.build(slot, self.custom_shaders, self.mirrors, resolve)?;
        self.free_materials.pop();
        // SAFETY: the buffer is mapped and holds `max_materials` items. The GPU does not read `slot`: it was
        // never used, or `destroy_material` waited for the GPU.
        unsafe { self.material_buf.memory.mapped.cast::<GpuMaterial>().add(slot as usize).write(gpu) };
        Ok(self.materials.spawn(material).expect("as many slots as pool places"))
    }

    /// `false` for a stale handle.
    pub fn set_mirror(
        &mut self,
        ctx: &VkContext,
        handle: MaterialHandle,
        mirror: Option<Mirror>,
    ) -> Result<bool, EngineError> {
        let Some(material) = self.materials.get_mut(handle) else { return Ok(false) };
        ctx.wait_idle()?;
        // SAFETY: the buffer is mapped, `create_material` wrote this item, and the GPU is idle.
        let gpu = unsafe { &mut *self.material_buf.memory.mapped.cast::<GpuMaterial>().add(material.slot as usize) };
        gpu.set_mirror(material, mirror, self.mirrors)?;
        Ok(true)
    }

    pub fn destroy_material(&mut self, ctx: &VkContext, handle: MaterialHandle) -> Result<bool, EngineError> {
        if !self.materials.contains(handle) {
            return Ok(false);
        }
        ctx.wait_idle()?;
        self.remove_material(handle);
        Ok(true)
    }

    pub fn create_lightmap(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        staging: &mut Staging,
        d: &LightmapDesc<'_>,
    ) -> Result<LightmapHandle, EngineError> {
        if !(1..=MAX_LIGHTMAP_LAYERS as u32).contains(&d.layers) || !(1..=MAX_LIGHTMAP_PAGES as u32).contains(&d.pages)
        {
            let measured = format!("{} layers, {} pages", d.layers, d.pages);
            let limit = format!("1 to {MAX_LIGHTMAP_LAYERS} layers, 1 to {MAX_LIGHTMAP_PAGES} pages");
            return Err(EngineError::new(error::INVALID_TEXTURE_DATA, "create_lightmap", measured, limit));
        }
        let images = d.pages.saturating_mul(d.layers);
        check_size(ctx, "create_lightmap", (d.width, d.height, images), d.color.len())?;
        if let Some(direction) = d.direction {
            check_size(ctx, "create_lightmap direction", (d.width, d.height, images), direction.len())?;
        }
        if self.lightmaps.len() == self.lightmaps.stats().capacity {
            return Err(pool_full("lightmaps", self.lightmaps.len()));
        }
        let desc = |label, format| ImageDesc {
            layers: images,
            view_type: vk::ImageViewType::TYPE_2D_ARRAY,
            ..sampled(label, d.width, d.height, format)
        };
        let color = create_texture(ctx, allocator, staging, &desc("lightmap", HDR_FORMAT), d.color, None)?;
        let direction = match d.direction {
            None => None,
            Some(texels) => {
                let desc = desc("lightmap direction", vk::Format::R8G8B8A8_UNORM);
                match create_texture(ctx, allocator, staging, &desc, texels, None) {
                    Ok(image) => Some(image),
                    Err(e) => {
                        allocator.destroy_image(&ctx.device, &color);
                        return Err(e);
                    }
                }
            }
        };
        let lightmap = Lightmap { color, direction, pages: d.pages, layers: d.layers };
        Ok(self.lightmaps.spawn(lightmap).expect("checked above"))
    }

    pub fn destroy_lightmap(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        handle: LightmapHandle,
    ) -> Result<bool, EngineError> {
        let Some(l) = self.lightmaps.despawn(handle) else {
            return Ok(false);
        };
        ctx.wait_idle()?;
        for image in [Some(&l.color), l.direction.as_ref()].into_iter().flatten() {
            allocator.destroy_image(&ctx.device, image);
        }
        Ok(true)
    }

    pub fn create_cubemap(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        staging: &mut Staging,
        size: u32,
        faces: &[u32],
    ) -> Result<CubemapHandle, EngineError> {
        check_size(ctx, "create_cubemap", (size, size, 6), faces.len())?;
        if self.cubemaps.len() == self.cubemaps.stats().capacity {
            return Err(pool_full("cubemaps", self.cubemaps.len()));
        }
        let desc =
            ImageDesc { layers: 6, view_type: vk::ImageViewType::CUBE, ..sampled("cubemap", size, size, HDR_FORMAT) };
        let image = create_texture(ctx, allocator, staging, &desc, faces, Some(average_hdr))?;
        Ok(self.cubemaps.spawn(Cubemap(image)).expect("checked above"))
    }

    pub fn destroy_cubemap(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        handle: CubemapHandle,
    ) -> Result<bool, EngineError> {
        let Some(c) = self.cubemaps.despawn(handle) else {
            return Ok(false);
        };
        ctx.wait_idle()?;
        allocator.destroy_image(&ctx.device, &c.0);
        Ok(true)
    }

    pub fn create_sky_texture(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        staging: &mut Staging,
        (width, height): (u32, u32),
        texels: &[u32],
    ) -> Result<SkyTextureHandle, EngineError> {
        check_size(ctx, "create_sky_texture", (width, height, 1), texels.len())?;
        if self.skies.len() == self.skies.stats().capacity {
            return Err(pool_full("sky textures", self.skies.len()));
        }
        let desc = sampled("sky texture", width, height, HDR_FORMAT);
        let image = create_texture(ctx, allocator, staging, &desc, texels, Some(average_hdr))?;
        Ok(self.skies.spawn(SkyTexture(image)).expect("checked above"))
    }

    pub fn destroy_sky_texture(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        handle: SkyTextureHandle,
    ) -> Result<bool, EngineError> {
        let Some(s) = self.skies.despawn(handle) else {
            return Ok(false);
        };
        ctx.wait_idle()?;
        allocator.destroy_image(&ctx.device, &s.0);
        Ok(true)
    }

    pub fn create_color_table(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        staging: &mut Staging,
        grade: impl Fn(Vec3) -> Vec3,
    ) -> Result<ColorTableHandle, EngineError> {
        const N: u32 = 32;
        if self.color_tables.len() == self.color_tables.stats().capacity {
            return Err(pool_full("color tables", self.color_tables.len()));
        }
        let texel = |i: u32| {
            let c = Vec3::new((i % N) as f32, (i / N % N) as f32, (i / N / N) as f32) / (N - 1) as f32;
            let [r, g, b] = grade(c).to_array().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
            [r, g, b, 255]
        };
        let data: Vec<u8> = (0..N * N * N).flat_map(texel).collect();
        let desc = ImageDesc {
            view_type: vk::ImageViewType::TYPE_3D,
            ..sampled("color table", N, N, vk::Format::R8G8B8A8_UNORM)
        };
        let region = copy_region(0, 0, 0..1, (N, N)).image_extent(vk::Extent3D { width: N, height: N, depth: N });
        let image = upload_new(ctx, allocator, staging, &desc, &data, &[region])?;
        Ok(self.color_tables.spawn(ColorTable(image)).expect("checked above"))
    }

    pub fn destroy_color_table(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        handle: ColorTableHandle,
    ) -> Result<bool, EngineError> {
        let Some(t) = self.color_tables.despawn(handle) else {
            return Ok(false);
        };
        ctx.wait_idle()?;
        allocator.destroy_image(&ctx.device, &t.0);
        Ok(true)
    }

    /// The device must be idle.
    pub fn destroy(&self, device: &Device, allocator: &mut GpuAllocator) {
        let textures = self.textures.as_slice().iter().map(|t| &t.image);
        let lightmaps = self.lightmaps.as_slice().iter().flat_map(|l| [Some(&l.color), l.direction.as_ref()]).flatten();
        let cubemaps = self.cubemaps.as_slice().iter().map(|c| &c.0);
        let skies = self.skies.as_slice().iter().map(|s| &s.0);
        let tables = self.color_tables.as_slice().iter().map(|t| &t.0);
        let fallbacks = [&self.white, &self.black_cube, &self.black_sky, &self.black_table];
        for image in textures.chain(lightmaps).chain(cubemaps).chain(skies).chain(tables).chain(fallbacks) {
            allocator.destroy_image(device, image);
        }
        for buffer in [&self.vertex_buf, &self.index_buf, &self.skin_buf, &self.material_buf] {
            allocator.destroy_buffer(device, buffer);
        }
    }
}

/// 4 bytes per texel, linear filtering guaranteed.
pub(crate) const HDR_FORMAT: vk::Format = vk::Format::E5B9G9R9_UFLOAT_PACK32;

fn pool_full(what: &str, capacity: usize) -> EngineError {
    EngineError::new(error::RESOURCE_POOL_FULL, what, format!("{capacity} + 1"), capacity.to_string())
}

fn check_size(ctx: &VkContext, what: &str, (w, h, layers): (u32, u32, u32), texels: usize) -> Result<(), EngineError> {
    let limits = &ctx.phys_props.limits;
    let (side, max_layers) = (limits.max_image_dimension_cube, limits.max_image_array_layers);
    let bad =
        |measured: String, limit: String| Err(EngineError::new(error::INVALID_TEXTURE_DATA, what, measured, limit));
    if !(1..=side).contains(&w) || !(1..=side).contains(&h) || !(1..=max_layers).contains(&layers) {
        return bad(format!("{w}x{h}, {layers} images"), format!("1..={side} per side, 1..={max_layers} images"));
    }
    let expected = w as usize * h as usize * layers as usize;
    if texels != expected {
        return bad(format!("{texels} texels"), format!("{expected} texels"));
    }
    Ok(())
}

pub(crate) fn sampled(label: &str, width: u32, height: u32, format: vk::Format) -> ImageDesc<'_> {
    let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
    ImageDesc::target(label, vk::Extent2D { width, height }, format, usage)
}

fn create_rgba8(
    ctx: &VkContext,
    allocator: &mut GpuAllocator,
    staging: &mut Staging,
    desc: &TextureArrayDesc<'_>,
    layers: u32,
    pixels: &[u8],
    generate_mips: bool,
) -> Result<GpuImage, EngineError> {
    let (texels, rest) = pixels.as_chunks::<4>();
    if !rest.is_empty() {
        let measured = format!("{} bytes", pixels.len());
        let limit = "4 bytes per pixel";
        return Err(EngineError::new(error::INVALID_TEXTURE_DATA, "create_texture_array", measured, limit));
    }
    check_size(ctx, "create_texture_array", (desc.width, desc.height, layers), texels.len())?;
    let texels: Vec<u32> = texels.iter().map(|&p| u32::from_le_bytes(p)).collect();
    let (format, average): (_, Average) =
        if desc.srgb { (vk::Format::R8G8B8A8_SRGB, average_srgb) } else { (vk::Format::R8G8B8A8_UNORM, average_unorm) };
    let image = ImageDesc {
        layers,
        view_type: vk::ImageViewType::TYPE_2D_ARRAY,
        ..sampled("texture array", desc.width, desc.height, format)
    };
    create_texture(ctx, allocator, staging, &image, &texels, generate_mips.then_some(average))
}

/// `None` for a normal map that claims to be a color.
pub(crate) fn block_format(format: BlockFormat, srgb: bool) -> Option<vk::Format> {
    Some(match (format, srgb) {
        (BlockFormat::Bc1, true) => vk::Format::BC1_RGB_SRGB_BLOCK,
        (BlockFormat::Bc1, false) => vk::Format::BC1_RGB_UNORM_BLOCK,
        (BlockFormat::Bc3, true) => vk::Format::BC3_SRGB_BLOCK,
        (BlockFormat::Bc3, false) => vk::Format::BC3_UNORM_BLOCK,
        (BlockFormat::Bc5, false) => vk::Format::BC5_UNORM_BLOCK,
        (BlockFormat::Bc5, true) => return None,
    })
}

fn create_blocks(
    ctx: &VkContext,
    allocator: &mut GpuAllocator,
    staging: &mut Staging,
    desc: &TextureArrayDesc<'_>,
    format: BlockFormat,
    mips: u32,
    layers: &[&[u8]],
) -> Result<GpuImage, EngineError> {
    let what = "create_texture_array";
    let bad =
        |measured: String, limit: String| Err(EngineError::new(error::INVALID_TEXTURE_DATA, what, measured, limit));
    if !ctx.block_textures {
        return bad(format!("{format:?} data"), "RGBA8: this GPU has no BC textures".into());
    }
    let (w, h) = (desc.width, desc.height);
    check_size(ctx, what, (w, h, layers.len() as u32), w as usize * h as usize * layers.len())?;
    let most = w.max(h).ilog2() + 1;
    if !(1..=most).contains(&mips) {
        return bad(format!("{mips} mips"), format!("1..={most} for {w}x{h}"));
    }
    let Some(vk_format) = block_format(format, desc.srgb) else {
        return bad("BC5 with srgb: true".into(), "srgb: false".into());
    };
    let mut regions = Vec::with_capacity(layers.len() * mips as usize);
    let mut start = 0;
    for (layer, bytes) in layers.iter().enumerate() {
        let mut at = 0;
        for mip in 0..mips {
            let (mw, mh) = ((w >> mip).max(1), (h >> mip).max(1));
            let size = format.mip_bytes(mw, mh);
            if at + size > bytes.len() {
                let measured = format!("layer {layer}: {} bytes left for mip {mip}", bytes.len() - at);
                return bad(measured, format!("{size} bytes for {mw}x{mh} {format:?}"));
            }
            regions.push(copy_region(start + at, mip, layer as u32..layer as u32 + 1, (mw, mh)));
            at += size;
        }
        if at != bytes.len() {
            return bad(format!("layer {layer}: {} bytes", bytes.len()), format!("{at} bytes for {mips} mips"));
        }
        start += at;
    }
    let image = ImageDesc {
        layers: layers.len() as u32,
        mips,
        view_type: vk::ImageViewType::TYPE_2D_ARRAY,
        ..sampled("block texture array", w, h, vk_format)
    };
    upload_new(ctx, allocator, staging, &image, &layers.concat(), &regions)
}

pub(crate) fn copy_region(
    offset: usize,
    mip: u32,
    layers: Range<u32>,
    (width, height): (u32, u32),
) -> vk::BufferImageCopy {
    vk::BufferImageCopy::default()
        .buffer_offset(offset as u64)
        .image_subresource(vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: mip,
            base_array_layer: layers.start,
            layer_count: layers.end - layers.start,
        })
        .image_extent(vk::Extent3D { width, height, depth: 1 })
}

pub(crate) fn upload_new(
    ctx: &VkContext,
    allocator: &mut GpuAllocator,
    staging: &mut Staging,
    desc: &ImageDesc<'_>,
    data: &[u8],
    regions: &[vk::BufferImageCopy],
) -> Result<GpuImage, EngineError> {
    let image = allocator.create_image(&ctx.device, desc)?;
    if let Err(e) = staging.upload_image(ctx, allocator, &image, data, regions) {
        allocator.destroy_image(&ctx.device, &image);
        return Err(e);
    }
    Ok(image)
}

/// Mean of four texels.
type Average = fn([u32; 4]) -> u32;

/// Creates and fills a sampled image. With `average`, a full mip chain is built.
fn create_texture(
    ctx: &VkContext,
    allocator: &mut GpuAllocator,
    staging: &mut Staging,
    desc: &ImageDesc<'_>,
    texels: &[u32],
    average: Option<Average>,
) -> Result<GpuImage, EngineError> {
    let vk::Extent2D { width, height } = desc.extent;
    let (data, regions) = build_mips(width, height, desc.layers, texels, average);
    let desc = ImageDesc { mips: regions.len() as u32, ..*desc };
    // SAFETY: `u32` has no padding.
    upload_new(ctx, allocator, staging, &desc, unsafe { as_bytes(&data) }, &regions)
}

fn srgb_u8_to_linear(c: u8) -> f32 {
    let x = f32::from(c) / 255.0;
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb_u8(x: f32) -> u8 {
    let c = x.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

fn average_channels(t: [u32; 4], decode: fn(u8) -> f32, encode: fn(f32) -> u8) -> u32 {
    let t = t.map(u32::to_le_bytes);
    let mean = |c: usize, decode: fn(u8) -> f32| t.iter().map(|p| decode(p[c])).sum::<f32>() / 4.0;
    let alpha = (mean(3, f32::from)).round() as u8;
    u32::from_le_bytes([encode(mean(0, decode)), encode(mean(1, decode)), encode(mean(2, decode)), alpha])
}

fn average_srgb(t: [u32; 4]) -> u32 {
    average_channels(t, srgb_u8_to_linear, linear_to_srgb_u8)
}

fn average_unorm(t: [u32; 4]) -> u32 {
    average_channels(t, f32::from, |x| x.round() as u8)
}

pub(crate) fn average_hdr(t: [u32; 4]) -> u32 {
    rgb9e5(t.map(from_rgb9e5).into_iter().sum::<Vec3>() / 4.0)
}

/// Texels of all mips, level by level with all layers of a level together, and their copy regions.
pub(crate) fn build_mips(
    width: u32,
    height: u32,
    layers: u32,
    base: &[u32],
    average: Option<Average>,
) -> (Vec<u32>, Vec<vk::BufferImageCopy>) {
    let mips = if average.is_some() { width.max(height).ilog2() + 1 } else { 1 };
    let mut out = base.to_vec();
    let mut regions = Vec::with_capacity(mips as usize);
    let (mut w, mut h, mut start) = (width, height, 0);
    for mip in 0..mips {
        if let Some(average) = average.filter(|_| mip > 0) {
            let (pw, ph, from) = (w, h, start);
            (w, h, start) = ((w / 2).max(1), (h / 2).max(1), out.len());
            for layer in 0..layers {
                for y in 0..h {
                    for x in 0..w {
                        let at = |dx: u32, dy: u32| {
                            let (sx, sy) = ((x * 2 + dx).min(pw - 1), (y * 2 + dy).min(ph - 1));
                            out[from + ((layer * ph + sy) * pw + sx) as usize]
                        };
                        let texel = average([at(0, 0), at(1, 0), at(0, 1), at(1, 1)]);
                        out.push(texel);
                    }
                }
            }
        }
        regions.push(copy_region(start * 4, mip, 0..layers, (w, h)));
    }
    (out, regions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertex_is_24_bytes_and_packs_attributes() {
        assert_eq!(size_of::<Vertex>(), 24);
        let v = Vertex::new(
            Vec3::new(1.5, -2.0, 3.25),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(4.5, -1.25),
            Vec2::new(0.5, 1.0),
        );
        assert_eq!(v.pos, [1.5, -2.0, 3.25]);
        assert_eq!(v.normal, [0, 127, 0, 0]);
        assert!((f16_to_f32(v.uv[0]) - 4.5).abs() < 1e-3);
        assert!((f16_to_f32(v.uv[1]) + 1.25).abs() < 1e-3);
        assert_eq!(v.uv2[1], 65535);
    }

    #[test]
    fn f16_conversion_handles_extremes_and_negatives() {
        for &x in &[0.0f32, -0.0, 1.0, -1.0, 0.125, 16.0, -32.5, 1e-5] {
            let rt = f16_to_f32(f32_to_f16(x));
            assert!((rt - x).abs() <= x.abs() * 1e-2 + 1e-4, "mismatch for {x}: got {rt}");
        }
        // Huge finite numbers clamp to finite 65504.0 rather than Inf.
        assert_eq!(f16_to_f32(f32_to_f16(100_000.0)), 65504.0);
        assert_eq!(f16_to_f32(f32_to_f16(-100_000.0)), -65504.0);
    }

    #[test]
    fn mips_cover_all_levels_and_average_per_layer() {
        // 8x4, layer 0 all 200, layer 1 all 40.
        let base = [[0xFFC8_C8C8u32; 32], [0x0028_2828; 32]].concat();
        let (texels, regions) = build_mips(8, 4, 2, &base, Some(average_srgb));
        let sizes: Vec<_> = regions.iter().map(|r| (r.image_extent.width, r.image_extent.height)).collect();
        assert_eq!(sizes, [(8, 4), (4, 2), (2, 1), (1, 1)]);
        let starts: Vec<_> = regions.iter().map(|r| r.buffer_offset / 4).collect();
        assert_eq!(starts, [0, 64, 80, 84]);
        assert_eq!((texels.len(), texels[84], texels[85]), (86, 0xFFC8_C8C8, 0x0028_2828));
        assert_eq!(build_mips(8, 4, 2, &base, None).1.len(), 1);
        // sRGB averages light, plain data averages numbers.
        assert_eq!(average_srgb([0, 0, 0xFFFF_FFFF, 0xFFFF_FFFF]), 0x80BC_BCBC);
        assert_eq!(average_unorm([0, 0, 0xFFFF_FFFF, 0xFFFF_FFFF]), 0x8080_8080);
    }
}
