//! The UI pass: draws `ui::Ui` at output resolution, after the upscale.

use std::mem::offset_of;

use ash::{Device, vk};

use crate::core::error::{self, AngineError, VkCtx};
use crate::render::FRAMES_IN_FLIGHT;
use crate::render::alloc::{GpuAllocator, GpuBuffer, GpuImage, ImageDesc, MemoryKind, Staging, as_bytes};
use crate::render::context::VkContext;
use crate::render::pipeline::Pipelines;
use crate::render::resource::{copy_region, upload_new};
use crate::ui::{Font, Image, Ui, Vertex};

/// Font atlas and images together.
const MAX_TEXTURES: usize = 64;

/// Attributes of `ui.vert`.
pub(crate) const UI_ATTRIBUTES: [(vk::Format, usize); 5] = [
    (vk::Format::R32G32_SFLOAT, offset_of!(Vertex, pos)),
    (vk::Format::R32G32_SFLOAT, offset_of!(Vertex, uv)),
    (vk::Format::R8G8B8A8_UNORM, offset_of!(Vertex, color)),
    (vk::Format::R32G32B32A32_SFLOAT, offset_of!(Vertex, shape)),
    (vk::Format::R32_SFLOAT, offset_of!(Vertex, shape) + 16),
];

pub(crate) struct UiPass {
    /// Per slot: vertices, then indices. Always mapped.
    ring: GpuBuffer,
    max_quads: usize,
    sampler: vk::Sampler,
    pool: vk::DescriptorPool,
    /// By texture id. Unused ones show `missing`.
    sets: Vec<vk::DescriptorSet>,
    images: Vec<GpuImage>,
    /// Magenta, as in `Ui::raster`.
    missing: GpuImage,
}

const QUAD_VERTICES: usize = 4 * size_of::<Vertex>();
const QUAD_INDICES: usize = 6 * size_of::<u32>();

impl UiPass {
    pub fn new(
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        staging: &mut Staging,
        set_layout: vk::DescriptorSetLayout,
        max_quads: usize,
    ) -> Result<Self, AngineError> {
        let device = &ctx.device;
        let bytes = (max_quads.max(1) * (QUAD_VERTICES + QUAD_INDICES) * FRAMES_IN_FLIGHT) as u64;
        let usage = vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::INDEX_BUFFER;
        let ring = allocator.create_buffer(device, bytes, usage, MemoryKind::Upload, "ui ring")?;
        let missing = upload(ctx, allocator, staging, (1, 1), false, &[255, 0, 255, 255])?;
        let edge = vk::SamplerAddressMode::CLAMP_TO_EDGE;
        let sampler_ci = vk::SamplerCreateInfo::default().address_mode_u(edge).address_mode_v(edge);
        let count = MAX_TEXTURES as u32;
        let sizes =
            [vk::DescriptorPoolSize { ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER, descriptor_count: count }];
        let pool_ci = vk::DescriptorPoolCreateInfo::default().max_sets(count).pool_sizes(&sizes);
        let layouts = [set_layout; MAX_TEXTURES];
        // SAFETY: valid device and create infos; the pool holds exactly these sets.
        let (sampler, pool, sets) = unsafe {
            let sampler = device.create_sampler(&sampler_ci, None).ctx("vkCreateSampler")?;
            let pool = device.create_descriptor_pool(&pool_ci, None).ctx("vkCreateDescriptorPool")?;
            let set_ci = vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&layouts);
            (sampler, pool, device.allocate_descriptor_sets(&set_ci).ctx("vkAllocateDescriptorSets")?)
        };
        let this = Self { ring, max_quads, sampler, pool, sets, images: Vec::new(), missing };
        this.write_sets(device);
        Ok(this)
    }

    /// No set may be in use by the GPU.
    fn write_sets(&self, device: &Device) {
        for (i, &set) in self.sets.iter().enumerate() {
            let info = [vk::DescriptorImageInfo::default()
                .sampler(self.sampler)
                .image_view(self.images.get(i).unwrap_or(&self.missing).view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let write = [vk::WriteDescriptorSet::default()
                .dst_set(set)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&info)];
            // SAFETY: the caller made sure that the sets are idle; all handles are live.
            unsafe { device.update_descriptor_sets(&write, &[]) };
        }
    }

    pub fn set_textures(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        staging: &mut Staging,
        font: &Font<'_>,
        images: &[Image<'_>],
    ) -> Result<(), AngineError> {
        if images.len() >= MAX_TEXTURES {
            let (n, limit) = (images.len().to_string(), (MAX_TEXTURES - 1).to_string());
            return Err(AngineError::new(error::RESOURCE_POOL_FULL, "ui images", n, limit));
        }
        for (i, image) in images.iter().enumerate() {
            let expected = image.width * image.height * 4;
            if expected == 0 || image.rgba.len() != expected {
                let measured = format!("{}x{}, {} bytes", image.width, image.height, image.rgba.len());
                let what = format!("ui image {}", i + 1);
                return Err(AngineError::new(error::INVALID_TEXTURE_DATA, what, measured, "width * height * 4 bytes"));
            }
        }
        ctx.wait_idle()?;
        for image in self.images.drain(..) {
            allocator.destroy_image(&ctx.device, &image);
        }
        // Until all are loaded the old views must not be reachable.
        self.write_sets(&ctx.device);
        let (atlas, w, h) = font.atlas();
        self.images.push(upload(ctx, allocator, staging, (w, h), true, atlas)?);
        for i in images {
            self.images.push(upload(ctx, allocator, staging, (i.width, i.height), false, i.rgba)?);
        }
        self.write_sets(&ctx.device);
        Ok(())
    }

    /// E0404 when `ui` does not fit. Call before anything of the frame is acquired.
    pub fn check(&self, ui: &Ui<'_>) -> Result<(), AngineError> {
        let quads = ui.vertices().len() / 4;
        if quads > self.max_quads {
            let limit = format!("{} (RenderConfig::max_ui_quads)", self.max_quads);
            return Err(AngineError::new(error::RESOURCE_POOL_FULL, "ui quads", quads.to_string(), limit));
        }
        Ok(())
    }

    /// Records into the open render pass of the output. The GPU must be done with `slot`.
    pub fn record(
        &self,
        device: &Device,
        cmd: vk::CommandBuffer,
        slot: usize,
        pipelines: &Pipelines,
        output: vk::Extent2D,
        ui: &Ui<'_>,
    ) {
        let vertices_at = slot * self.max_quads * (QUAD_VERTICES + QUAD_INDICES);
        let indices_at = vertices_at + self.max_quads * QUAD_VERTICES;
        // SAFETY: `Vertex` is twenty-byte and four-byte fields without padding, `u32` has none.
        let (vertices, indices) = unsafe { (as_bytes(ui.vertices()), as_bytes(ui.indices())) };
        for (at, bytes) in [(vertices_at, vertices), (indices_at, indices)] {
            // SAFETY: the ring is mapped, `check` made sure that both fit, and the GPU is done with `slot`.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.ring.memory.mapped.add(at), bytes.len());
            }
        }
        let viewport = [vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: output.width as f32,
            height: output.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        }];
        let push = [2.0 / output.width as f32, 2.0 / output.height as f32];
        let (point, layout) = (vk::PipelineBindPoint::GRAPHICS, pipelines.ui_layout);
        // SAFETY: `cmd` is recording in a render pass that matches the pipeline; all handles outlive the frame.
        unsafe {
            device.cmd_bind_pipeline(cmd, point, pipelines.ui);
            device.cmd_set_viewport(cmd, 0, &viewport);
            device.cmd_set_scissor(cmd, 0, &[vk::Rect2D { offset: vk::Offset2D::default(), extent: output }]);
            device.cmd_push_constants(cmd, layout, vk::ShaderStageFlags::VERTEX, 0, as_bytes(&push));
            device.cmd_bind_vertex_buffers(cmd, 0, &[self.ring.raw], &[vertices_at as u64]);
            device.cmd_bind_index_buffer(cmd, self.ring.raw, indices_at as u64, vk::IndexType::UINT32);
            for b in ui.batches() {
                let set = self.sets[(b.texture as usize).min(MAX_TEXTURES - 1)];
                device.cmd_bind_descriptor_sets(cmd, point, layout, 0, &[set], &[]);
                device.cmd_draw_indexed(cmd, b.count, 1, b.first, 0, 0);
            }
        }
    }

    /// The device must be idle.
    pub fn destroy(&self, device: &Device, allocator: &mut GpuAllocator) {
        for image in self.images.iter().chain([&self.missing]) {
            allocator.destroy_image(device, image);
        }
        allocator.destroy_buffer(device, &self.ring);
        // SAFETY: device is idle and these handles are not used again.
        unsafe {
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_sampler(self.sampler, None);
        }
    }
}

/// `coverage` = one byte per pixel, read as white with that alpha. Otherwise RGBA8.
fn upload(
    ctx: &VkContext,
    allocator: &mut GpuAllocator,
    staging: &mut Staging,
    (width, height): (usize, usize),
    coverage: bool,
    data: &[u8],
) -> Result<GpuImage, AngineError> {
    let side = ctx.phys_props.limits.max_image_dimension2_d as usize;
    if width > side || height > side {
        let (measured, limit) = (format!("{width}x{height}"), format!("{side} per side"));
        return Err(AngineError::new(error::INVALID_TEXTURE_DATA, "ui texture", measured, limit));
    }
    let one = vk::ComponentSwizzle::ONE;
    let (format, swizzle) = if coverage {
        (vk::Format::R8_UNORM, vk::ComponentMapping { r: one, g: one, b: one, a: vk::ComponentSwizzle::R })
    } else {
        // UNORM: colors stay sRGB encoded all the way, like the output.
        (vk::Format::R8G8B8A8_UNORM, vk::ComponentMapping::default())
    };
    let extent = vk::Extent2D { width: width as u32, height: height as u32 };
    let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
    let desc = ImageDesc { swizzle, ..ImageDesc::target("ui texture", extent, format, usage) };
    upload_new(ctx, allocator, staging, &desc, data, &[copy_region(0, 0, 0..1, (extent.width, extent.height))])
}
