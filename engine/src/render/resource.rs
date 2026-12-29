//! Meshes, texture arrays and materials behind generational handles (`core::pool`).

use ash::{Device, vk};
use glam::{Vec2, Vec3};

use crate::core::error::{self, AngineError, VkCtx};
use crate::core::pool::{Handle, Pool, WhenFull};
use crate::render::RenderConfig;
use crate::render::alloc::{
    GpuAllocator, GpuBuffer, GpuImage, ImageDesc, MemoryKind, RangeAllocator, Staging, as_bytes,
};
use crate::render::context::VkContext;
use crate::render::pass::write_texture;
use crate::render::submit::DrawItem;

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

pub struct Mesh {
    pub(crate) first_vertex: u32,
    vertex_count: u32,
    pub(crate) first_index: u32,
    pub(crate) index_count: u32,
    pub(crate) sort_id: u16,
    pub(crate) sphere_center: Vec3,
    pub(crate) sphere_radius: f32,
}

pub type MeshHandle = Handle<Mesh>;

/// Sphere around the bounding box center. Not minimal, but never too small.
fn bounding_sphere(vertices: &[Vertex]) -> (Vec3, f32) {
    let points = || vertices.iter().map(|v| Vec3::from_array(v.pos));
    let min = points().fold(Vec3::INFINITY, Vec3::min);
    let max = points().fold(Vec3::NEG_INFINITY, Vec3::max);
    let center = (min + max) * 0.5;
    (center, points().map(|p| p.distance_squared(center)).fold(0.0, f32::max).sqrt())
}

pub struct TextureArrayDesc<'a> {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    /// Tightly packed sRGB RGBA8 pixels: `layers` contiguous slices of `width * height * 4` bytes.
    pub rgba8: &'a [u8],
    pub generate_mips: bool,
}

pub struct TextureArray {
    image: GpuImage,
    pub(crate) slot: u16,
    pub(crate) set: vk::DescriptorSet,
}

pub type TextureArrayHandle = Handle<TextureArray>;

#[derive(Clone, Copy, Debug)]
pub struct MaterialDesc {
    pub texture_array: TextureArrayHandle,
    pub layer: u32,
    /// Linear multiplier on the texture. Alpha is stored but unused until alpha test exists.
    pub base_color: [f32; 4],
    /// Skips shading: signs, screens, lamps.
    pub unlit: bool,
}

pub struct Material {
    texture_array: TextureArrayHandle,
    /// Copied into every instance: layer, tint rg, tint ba (half floats), flags.
    pub(crate) gpu: [u32; 4],
    pub(crate) sort_id: u16,
}

pub type MaterialHandle = Handle<Material>;

pub(crate) struct ResourceStore {
    meshes: Pool<Mesh>,
    textures: Pool<TextureArray>,
    materials: Pool<Material>,
    pub vertex_buf: GpuBuffer,
    pub index_buf: GpuBuffer,
    vertex_ranges: RangeAllocator,
    index_ranges: RangeAllocator,
    nearest_sampler: vk::Sampler,
    pub texture_layout: vk::DescriptorSetLayout,
    descriptor_pool: vk::DescriptorPool,
    free_desc_slots: Vec<(u16, vk::DescriptorSet)>,
    next_mesh_id: u16,
    next_mat_id: u16,
}

impl ResourceStore {
    pub fn new(ctx: &VkContext, allocator: &mut GpuAllocator, caps: &RenderConfig) -> Result<Self, AngineError> {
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

        let sci = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::NEAREST)
            .min_filter(vk::Filter::NEAREST)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::REPEAT)
            .address_mode_v(vk::SamplerAddressMode::REPEAT)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .min_lod(0.0)
            .max_lod(vk::LOD_CLAMP_NONE);
        // SAFETY: valid device and SamplerCreateInfo.
        let nearest_sampler = unsafe { ctx.device.create_sampler(&sci, None) }.ctx("vkCreateSampler")?;

        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        let dsl_ci = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        // SAFETY: valid device and layout binding slice.
        let texture_layout =
            unsafe { ctx.device.create_descriptor_set_layout(&dsl_ci, None) }.ctx("vkCreateDescriptorSetLayout")?;

        let max_tex = caps.max_texture_arrays.max(1);
        let pool_sizes = [vk::DescriptorPoolSize {
            ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            descriptor_count: max_tex as u32,
        }];
        let dp_ci = vk::DescriptorPoolCreateInfo::default().max_sets(max_tex as u32).pool_sizes(&pool_sizes);
        // SAFETY: valid device and DescriptorPoolCreateInfo.
        let descriptor_pool =
            unsafe { ctx.device.create_descriptor_pool(&dp_ci, None) }.ctx("vkCreateDescriptorPool")?;

        let layouts = vec![texture_layout; max_tex];
        let alloc_ci = vk::DescriptorSetAllocateInfo::default().descriptor_pool(descriptor_pool).set_layouts(&layouts);
        // SAFETY: `descriptor_pool` has exact capacity `max_tex` for `layouts`.
        let sets = unsafe { ctx.device.allocate_descriptor_sets(&alloc_ci) }.ctx("vkAllocateDescriptorSets")?;
        let free_desc_slots: Vec<(u16, vk::DescriptorSet)> =
            sets.into_iter().enumerate().rev().map(|(i, s)| (i as u16, s)).collect();

        Ok(Self {
            meshes: Pool::new(caps.max_meshes, WhenFull::Reject),
            textures: Pool::new(max_tex, WhenFull::Reject),
            materials: Pool::new(caps.max_materials, WhenFull::Reject),
            vertex_buf,
            index_buf,
            vertex_ranges: RangeAllocator::new(caps.max_vertices as u64),
            index_ranges: RangeAllocator::new(caps.max_indices as u64),
            nearest_sampler,
            texture_layout,
            descriptor_pool,
            free_desc_slots,
            next_mesh_id: 0,
            next_mat_id: 0,
        })
    }

    /// Everything one draw needs, or `None` when any handle on the way is stale.
    pub fn lookup(&self, item: &DrawItem) -> Option<(&Mesh, &Material, &TextureArray)> {
        let material = self.materials.get(item.material)?;
        Some((self.meshes.get(item.mesh)?, material, self.textures.get(material.texture_array)?))
    }

    pub fn create_mesh(
        &mut self,
        ctx: &VkContext,
        staging: &mut Staging,
        vertices: &[Vertex],
        indices: &[u32],
    ) -> Result<MeshHandle, AngineError> {
        if vertices.is_empty() || indices.len() < 3 || !indices.len().is_multiple_of(3) {
            return Err(AngineError::new(
                error::INVALID_MESH_DATA,
                "create_mesh",
                format!("vertices={}, indices={}", vertices.len(), indices.len()),
                "vertices >= 1, indices >= 3 and divisible by 3",
            ));
        }
        let vlen = vertices.len() as u32;
        if let Some(&bad) = indices.iter().find(|&&idx| idx >= vlen) {
            return Err(AngineError::new(
                error::INVALID_MESH_DATA,
                "create_mesh index out of bounds",
                format!("index {bad}"),
                format!("< {vlen}"),
            ));
        }
        if self.meshes.len() >= self.meshes.stats().capacity {
            return Err(AngineError::new(
                error::RESOURCE_POOL_FULL,
                "meshes",
                self.meshes.len().to_string(),
                self.meshes.stats().capacity.to_string(),
            ));
        }

        let v_start = self.vertex_ranges.alloc(vertices.len() as u64, 1).ok_or_else(|| {
            AngineError::new(
                error::GPU_OUT_OF_MEMORY,
                "shared_vertex_buffer",
                format!("used {} + request {} vertices", self.vertex_ranges.used(), vertices.len()),
                format!("{} vertices", self.vertex_ranges.capacity()),
            )
        })?;
        let i_start = match self.index_ranges.alloc(indices.len() as u64, 1) {
            Some(s) => s,
            None => {
                self.vertex_ranges.free(v_start, vertices.len() as u64);
                return Err(AngineError::new(
                    error::GPU_OUT_OF_MEMORY,
                    "shared_index_buffer",
                    format!("used {} + request {} indices", self.index_ranges.used(), indices.len()),
                    format!("{} indices", self.index_ranges.capacity()),
                ));
            }
        };

        // SAFETY: `Vertex` and `u32` have no padding.
        let (v_bytes, i_bytes) = unsafe { (as_bytes(vertices), as_bytes(indices)) };
        let uploaded = staging
            .upload_buffer(ctx, self.vertex_buf.raw, v_start * size_of::<Vertex>() as u64, v_bytes)
            .and_then(|()| staging.upload_buffer(ctx, self.index_buf.raw, i_start * 4, i_bytes));
        if let Err(e) = uploaded {
            self.vertex_ranges.free(v_start, vertices.len() as u64);
            self.index_ranges.free(i_start, indices.len() as u64);
            return Err(e);
        }

        let (sphere_center, sphere_radius) = bounding_sphere(vertices);
        let sort_id = self.next_mesh_id;
        self.next_mesh_id = self.next_mesh_id.wrapping_add(1);
        let mesh = Mesh {
            first_vertex: v_start as u32,
            vertex_count: vlen,
            first_index: i_start as u32,
            index_count: indices.len() as u32,
            sort_id,
            sphere_center,
            sphere_radius,
        };
        Ok(self.meshes.spawn(mesh).expect("mesh capacity checked above"))
    }

    pub fn destroy_mesh(&mut self, ctx: &VkContext, handle: MeshHandle) -> Result<bool, AngineError> {
        let Some(m) = self.meshes.despawn(handle) else {
            return Ok(false);
        };
        // The next mesh may be written to this range while a frame in flight still reads it.
        ctx.wait_idle()?;
        self.vertex_ranges.free(u64::from(m.first_vertex), u64::from(m.vertex_count));
        self.index_ranges.free(u64::from(m.first_index), u64::from(m.index_count));
        Ok(true)
    }

    pub fn create_texture_array(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        staging: &mut Staging,
        desc: &TextureArrayDesc<'_>,
    ) -> Result<TextureArrayHandle, AngineError> {
        let limits = &ctx.phys_props.limits;
        if desc.width == 0
            || desc.height == 0
            || desc.layers == 0
            || desc.width > limits.max_image_dimension2_d
            || desc.height > limits.max_image_dimension2_d
            || desc.layers > limits.max_image_array_layers
        {
            return Err(AngineError::new(
                error::INVALID_TEXTURE_DATA,
                "create_texture_array dimensions",
                format!("{}x{}x{}", desc.width, desc.height, desc.layers),
                format!(
                    "1..={} x 1..={} x 1..={}",
                    limits.max_image_dimension2_d, limits.max_image_dimension2_d, limits.max_image_array_layers
                ),
            ));
        }
        let expected_bytes = (desc.width as usize)
            .checked_mul(desc.height as usize)
            .and_then(|px| px.checked_mul(desc.layers as usize))
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| {
                AngineError::new(error::INVALID_TEXTURE_DATA, "create_texture_array", "overflow", "usize")
            })?;
        if desc.rgba8.len() != expected_bytes {
            return Err(AngineError::new(
                error::INVALID_TEXTURE_DATA,
                "create_texture_array byte length",
                format!("{} bytes", desc.rgba8.len()),
                format!("{expected_bytes} bytes"),
            ));
        }
        let Some((desc_slot, desc_set)) = self.free_desc_slots.pop() else {
            return Err(AngineError::new(
                error::RESOURCE_POOL_FULL,
                "texture_arrays",
                self.textures.len().to_string(),
                self.textures.stats().capacity.to_string(),
            ));
        };

        let mips = if desc.generate_mips { desc.width.max(desc.height).ilog2() + 1 } else { 1 };
        let (packed_bytes, regions) =
            build_mip_chain_rgba8_srgb(desc.width, desc.height, desc.layers, mips, desc.rgba8);
        let image = match allocator.create_image(
            &ctx.device,
            &ImageDesc {
                layers: desc.layers,
                mips,
                view_type: vk::ImageViewType::TYPE_2D_ARRAY,
                ..ImageDesc::target(
                    "texture array",
                    vk::Extent2D { width: desc.width, height: desc.height },
                    vk::Format::R8G8B8A8_SRGB,
                    vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
                )
            },
        ) {
            Ok(img) => img,
            Err(e) => {
                self.free_desc_slots.push((desc_slot, desc_set));
                return Err(e);
            }
        };

        if let Err(e) = staging.upload_image(ctx, allocator, &image, &packed_bytes, &regions) {
            allocator.destroy_image(&ctx.device, &image);
            self.free_desc_slots.push((desc_slot, desc_set));
            return Err(e);
        }

        write_texture(&ctx.device, desc_set, self.nearest_sampler, image.view);

        let tex = TextureArray { image, slot: desc_slot, set: desc_set };
        Ok(self.textures.spawn(tex).expect("descriptor slot matches texture pool capacity"))
    }

    pub fn destroy_texture_array(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        handle: TextureArrayHandle,
    ) -> Result<bool, AngineError> {
        let Some(tex) = self.textures.despawn(handle) else {
            return Ok(false);
        };
        ctx.wait_idle()?;
        self.free_desc_slots.push((tex.slot, tex.set));
        allocator.destroy_image(&ctx.device, &tex.image);
        Ok(true)
    }

    pub fn create_material(&mut self, desc: MaterialDesc) -> Result<MaterialHandle, AngineError> {
        let Some(tex) = self.textures.get(desc.texture_array) else {
            return Err(AngineError::new(
                error::INVALID_MATERIAL,
                "create_material texture_array",
                "stale or invalid TextureArrayHandle",
                "live TextureArrayHandle",
            ));
        };
        if desc.layer >= tex.image.layers {
            return Err(AngineError::new(
                error::INVALID_MATERIAL,
                "create_material layer",
                desc.layer.to_string(),
                format!("0..{}", tex.image.layers),
            ));
        }
        let sort_id = self.next_mat_id;
        self.next_mat_id = self.next_mat_id.wrapping_add(1);
        let [r, g, b, a] = desc.base_color;
        let half2 = |a, b| u32::from(f32_to_f16(a)) | u32::from(f32_to_f16(b)) << 16;
        let mat = Material {
            texture_array: desc.texture_array,
            gpu: [desc.layer, half2(r, g), half2(b, a), u32::from(desc.unlit)],
            sort_id,
        };
        self.materials.spawn(mat).ok_or_else(|| {
            AngineError::new(
                error::RESOURCE_POOL_FULL,
                "materials",
                self.materials.len().to_string(),
                self.materials.stats().capacity.to_string(),
            )
        })
    }

    pub fn destroy_material(&mut self, handle: MaterialHandle) -> bool {
        self.materials.despawn(handle).is_some()
    }

    /// The device must be idle.
    pub fn destroy(&self, device: &Device, allocator: &mut GpuAllocator) {
        for t in self.textures.as_slice() {
            allocator.destroy_image(device, &t.image);
        }
        allocator.destroy_buffer(device, &self.vertex_buf);
        allocator.destroy_buffer(device, &self.index_buf);
        // SAFETY: device is idle and these handles are not used again.
        unsafe {
            device.destroy_descriptor_pool(self.descriptor_pool, None);
            device.destroy_descriptor_set_layout(self.texture_layout, None);
            device.destroy_sampler(self.nearest_sampler, None);
        }
    }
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

/// Builds a linear-space box-filtered mip chain for every array layer and returns `(staging_bytes, copy_regions)`.
fn build_mip_chain_rgba8_srgb(
    width: u32,
    height: u32,
    layers: u32,
    mips: u32,
    base_rgba8: &[u8],
) -> (Vec<u8>, Vec<vk::BufferImageCopy>) {
    let mut out = Vec::with_capacity(base_rgba8.len() * 2);
    let mut regions = Vec::with_capacity(mips as usize);

    // Level 0: all layers are already contiguous.
    out.extend_from_slice(base_rgba8);
    regions.push(vk::BufferImageCopy {
        buffer_offset: 0,
        buffer_row_length: 0,
        buffer_image_height: 0,
        image_subresource: vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: layers,
        },
        image_offset: vk::Offset3D::default(),
        image_extent: vk::Extent3D { width, height, depth: 1 },
    });

    if mips <= 1 {
        return (out, regions);
    }

    let layer0_bytes = (width as usize) * (height as usize) * 4;
    let mut prev_layers: Vec<Vec<u8>> =
        (0..layers as usize).map(|l| base_rgba8[l * layer0_bytes..(l + 1) * layer0_bytes].to_vec()).collect();
    let (mut pw, mut ph) = (width, height);

    for mip in 1..mips {
        let nw = (pw / 2).max(1);
        let nh = (ph / 2).max(1);
        // Align each mip level offset to 4 bytes (already multiple of 4 since RGBA8).
        let level_offset = out.len() as u64;
        for prev in &mut prev_layers {
            let mut next = vec![0u8; (nw as usize) * (nh as usize) * 4];
            for y in 0..nh {
                for x in 0..nw {
                    let sx0 = (x * 2).min(pw - 1);
                    let sx1 = (x * 2 + 1).min(pw - 1);
                    let sy0 = (y * 2).min(ph - 1);
                    let sy1 = (y * 2 + 1).min(ph - 1);
                    let samples = [(sx0, sy0), (sx1, sy0), (sx0, sy1), (sx1, sy1)];
                    let mut acc = [0.0f32; 4];
                    for (sx, sy) in samples {
                        let idx = ((sy * pw + sx) as usize) * 4;
                        acc[0] += srgb_u8_to_linear(prev[idx]);
                        acc[1] += srgb_u8_to_linear(prev[idx + 1]);
                        acc[2] += srgb_u8_to_linear(prev[idx + 2]);
                        acc[3] += f32::from(prev[idx + 3]) / 255.0;
                    }
                    let dst = ((y * nw + x) as usize) * 4;
                    next[dst] = linear_to_srgb_u8(acc[0] * 0.25);
                    next[dst + 1] = linear_to_srgb_u8(acc[1] * 0.25);
                    next[dst + 2] = linear_to_srgb_u8(acc[2] * 0.25);
                    next[dst + 3] = (acc[3] * 0.25 * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
            out.extend_from_slice(&next);
            *prev = next;
        }
        regions.push(vk::BufferImageCopy {
            buffer_offset: level_offset,
            buffer_row_length: 0,
            buffer_image_height: 0,
            image_subresource: vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: mip,
                base_array_layer: 0,
                layer_count: layers,
            },
            image_offset: vk::Offset3D::default(),
            image_extent: vk::Extent3D { width: nw, height: nh, depth: 1 },
        });
        pw = nw;
        ph = nh;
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
    fn mip_chain_builds_all_levels_for_array() {
        let base = vec![200u8; 8 * 4 * 2 * 4]; // 8x4, 2 layers
        let (bytes, regions) = build_mip_chain_rgba8_srgb(8, 4, 2, 4, &base);
        assert_eq!(regions.len(), 4);
        assert_eq!(regions[0].image_extent, vk::Extent3D { width: 8, height: 4, depth: 1 });
        assert_eq!(regions[1].image_extent, vk::Extent3D { width: 4, height: 2, depth: 1 });
        assert_eq!(regions[2].image_extent, vk::Extent3D { width: 2, height: 1, depth: 1 });
        assert_eq!(regions[3].image_extent, vk::Extent3D { width: 1, height: 1, depth: 1 });
        // Total pixels per layer = 32 + 8 + 2 + 1 = 43 -> * 2 layers * 4 B = 344 B.
        assert_eq!(bytes.len(), 344);
    }
}
