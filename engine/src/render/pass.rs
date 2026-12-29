//! Internal targets, upscale rectangle, and recording of the two passes: forward, then post.

use ash::{Device, vk};

use crate::core::error::{AngineError, VkCtx};
use crate::render::PostSettings;
use crate::render::alloc::{GpuAllocator, GpuImage, ImageDesc, as_bytes};
use crate::render::context::VkContext;
use crate::render::pipeline::{ForwardPush, PipelineId, Pipelines, PostPush};
use crate::render::resource::ResourceStore;
use crate::render::submit::{Batcher, Camera};

const CLEAR_COLOR: [f32; 4] = [0.012, 0.018, 0.032, 1.0];

/// Where the internal image lands in the output, in output pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpscaleRect {
    pub x: u32,
    pub y: u32,
    /// Can exceed the output by less than one internal pixel (see `upscale_rect`); the rest is cut off.
    pub width: u32,
    pub height: u32,
    /// Output pixels per internal pixel when that is a whole number.
    pub integer_scale: Option<u32>,
}

/// Centered rectangle that keeps square pixels.
///
/// Uses the largest whole scale when that fills at least 80% of the limiting axis, else the exact
/// aspect fit. A whole scale may overhang by less than one internal pixel: 427 x 3 = 1281 fits 1280.
pub fn upscale_rect(internal: (u32, u32), output: (u32, u32)) -> UpscaleRect {
    let ((iw, ih), (ow, oh)) = (internal, output);
    // Largest k with i * k - o < k.
    let whole = |i: u32, o: u32| (o - 1) / (i - 1).max(1);
    let k = whole(iw, ow).min(whole(ih, oh));
    let fit = (f64::from(ow) / f64::from(iw)).min(f64::from(oh) / f64::from(ih));
    let (width, height, integer_scale) = if k >= 1 && f64::from(k) >= 0.8 * fit {
        (iw * k, ih * k, Some(k))
    } else {
        let scaled = |i: u32, o: u32| ((f64::from(i) * fit).round() as u32).clamp(1, o);
        (scaled(iw, ow), scaled(ih, oh), None)
    };
    UpscaleRect { x: ow.saturating_sub(width) / 2, y: oh.saturating_sub(height) / 2, width, height, integer_scale }
}

pub(crate) fn color_range(mips: u32, layers: u32) -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        base_mip_level: 0,
        level_count: mips,
        base_array_layer: 0,
        layer_count: layers,
    }
}

type Sync = (vk::PipelineStageFlags2, vk::AccessFlags2);

pub(crate) fn image_barrier(
    image: vk::Image,
    range: vk::ImageSubresourceRange,
    (src_stage, src_access): Sync,
    (dst_stage, dst_access): Sync,
    old: vk::ImageLayout,
    new: vk::ImageLayout,
) -> vk::ImageMemoryBarrier2<'static> {
    vk::ImageMemoryBarrier2::default()
        .image(image)
        .subresource_range(range)
        .src_stage_mask(src_stage)
        .src_access_mask(src_access)
        .dst_stage_mask(dst_stage)
        .dst_access_mask(dst_access)
        .old_layout(old)
        .new_layout(new)
}

/// Render targets at internal resolution, shared by both frames in flight (same queue, barriers order them).
pub(crate) struct InternalTargets {
    pub color: GpuImage,
    pub depth: GpuImage,
    sampler: vk::Sampler,
    pub set_layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
}

impl InternalTargets {
    pub fn new(ctx: &VkContext, allocator: &mut GpuAllocator, size: (u32, u32)) -> Result<Self, AngineError> {
        let device = &ctx.device;
        let extent = vk::Extent2D { width: size.0, height: size.1 };
        let hdr_use = vk::FormatFeatureFlags::COLOR_ATTACHMENT | vk::FormatFeatureFlags::SAMPLED_IMAGE;
        // 4 bytes per pixel instead of 8. Rendering to it is optional in Vulkan, so check.
        let hdr = if ctx.format_supports(vk::Format::B10G11R11_UFLOAT_PACK32, hdr_use) {
            vk::Format::B10G11R11_UFLOAT_PACK32
        } else {
            vk::Format::R16G16B16A16_SFLOAT
        };
        let color = allocator.create_image(
            device,
            &ImageDesc::target(
                "internal color",
                extent,
                hdr,
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            ),
        )?;
        let depth = allocator.create_image(
            device,
            &ImageDesc {
                aspect: vk::ImageAspectFlags::DEPTH,
                ..ImageDesc::target(
                    "internal depth",
                    extent,
                    vk::Format::D32_SFLOAT,
                    vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
                )
            },
        )?;

        // The shader uses texelFetch; the sampler only completes the descriptor.
        // SAFETY: valid device and create info.
        let sampler =
            unsafe { device.create_sampler(&vk::SamplerCreateInfo::default(), None) }.ctx("vkCreateSampler")?;
        // Bloom and the color LUT become bindings 1 and 2 of this set.
        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        let layout_ci = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        // SAFETY: valid device and bindings.
        let set_layout =
            unsafe { device.create_descriptor_set_layout(&layout_ci, None) }.ctx("vkCreateDescriptorSetLayout")?;
        let sizes = [vk::DescriptorPoolSize { ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER, descriptor_count: 1 }];
        let pool_ci = vk::DescriptorPoolCreateInfo::default().max_sets(1).pool_sizes(&sizes);
        // SAFETY: valid device and pool sizes.
        let pool = unsafe { device.create_descriptor_pool(&pool_ci, None) }.ctx("vkCreateDescriptorPool")?;
        let layouts = [set_layout];
        let set_ci = vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&layouts);
        // SAFETY: `pool` holds exactly this one set.
        let set = unsafe { device.allocate_descriptor_sets(&set_ci) }.ctx("vkAllocateDescriptorSets")?[0];
        write_texture(device, set, sampler, color.view);
        Ok(Self { color, depth, sampler, set_layout, pool, set })
    }

    /// The device must be idle.
    pub fn destroy(&self, device: &Device, allocator: &mut GpuAllocator) {
        allocator.destroy_image(device, &self.color);
        allocator.destroy_image(device, &self.depth);
        // SAFETY: device is idle and these handles are not used again.
        unsafe {
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_descriptor_set_layout(self.set_layout, None);
            device.destroy_sampler(self.sampler, None);
        }
    }
}

/// Points binding 0 of `set` at `view`. The set must not be in use by the GPU.
pub(crate) fn write_texture(device: &Device, set: vk::DescriptorSet, sampler: vk::Sampler, view: vk::ImageView) {
    let info = [vk::DescriptorImageInfo::default()
        .sampler(sampler)
        .image_view(view)
        .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
    let write = [vk::WriteDescriptorSet::default()
        .dst_set(set)
        .dst_binding(0)
        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
        .image_info(&info)];
    // SAFETY: all handles are live and the caller guarantees the set is idle.
    unsafe { device.update_descriptor_sets(&write, &[]) };
}

/// Timestamps: frame start, forward done, post done.
pub(crate) const QUERIES_PER_FRAME: u32 = 3;

pub(crate) struct FrameRecord<'a> {
    pub slot: usize,
    pub cmd: vk::CommandBuffer,
    /// Null when the queue has no timestamps.
    pub queries: vk::QueryPool,
    pub output_image: vk::Image,
    pub output_view: vk::ImageView,
    pub output_extent: vk::Extent2D,
    /// Layout the output is left in: present source or transfer source.
    pub output_final: vk::ImageLayout,
    pub camera: &'a Camera,
    pub post: &'a PostSettings,
    pub internal: &'a InternalTargets,
    pub pipelines: &'a Pipelines,
    pub resources: &'a ResourceStore,
    pub batcher: &'a Batcher,
}

pub(crate) fn record_frame(device: &Device, r: &FrameRecord<'_>) -> Result<(), AngineError> {
    let cmd = r.cmd;
    let begin = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
    let first_query = r.slot as u32 * QUERIES_PER_FRAME;
    let stamp = |i: u32, stage: vk::PipelineStageFlags2| {
        if r.queries != vk::QueryPool::null() {
            // SAFETY: `cmd` is recording and the query was reset at the start of this command buffer.
            unsafe { device.cmd_write_timestamp2(cmd, stage, r.queries, first_query + i) };
        }
    };
    // SAFETY: the fence of this slot was waited on, so `cmd` and its queries are idle.
    unsafe {
        device.begin_command_buffer(cmd, &begin).ctx("vkBeginCommandBuffer")?;
        if r.queries != vk::QueryPool::null() {
            device.cmd_reset_query_pool(cmd, r.queries, first_query, QUERIES_PER_FRAME);
        }
    }
    stamp(0, vk::PipelineStageFlags2::TOP_OF_PIPE);
    record_forward(device, r);
    stamp(1, vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT);
    record_post(device, r);
    stamp(2, vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT);
    // SAFETY: `cmd` is recording and no render pass is open.
    unsafe { device.end_command_buffer(cmd) }.ctx("vkEndCommandBuffer")
}

const COLOR_WRITE: Sync = (vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags2::COLOR_ATTACHMENT_WRITE);

/// 3D scene at internal resolution.
fn record_forward(device: &Device, r: &FrameRecord<'_>) {
    let (cmd, extent) = (r.cmd, r.internal.color.extent);
    let depth_tests = vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS;
    let depth_write = vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE;
    let barriers = [
        // Waits for the previous frame's post pass to finish reading.
        image_barrier(
            r.internal.color.raw,
            color_range(1, 1),
            (vk::PipelineStageFlags2::FRAGMENT_SHADER, vk::AccessFlags2::NONE),
            COLOR_WRITE,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        ),
        image_barrier(
            r.internal.depth.raw,
            vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::DEPTH, ..color_range(1, 1) },
            (depth_tests, depth_write),
            (depth_tests, depth_write | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ),
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
        ),
    ];
    let color = [vk::RenderingAttachmentInfo::default()
        .image_view(r.internal.color.view)
        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: CLEAR_COLOR } })];
    let depth = vk::RenderingAttachmentInfo::default()
        .image_view(r.internal.depth.view)
        .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::DONT_CARE)
        .clear_value(vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: 1.0, stencil: 0 } });
    let area = vk::Rect2D { offset: vk::Offset2D::default(), extent };
    let rendering = vk::RenderingInfo::default()
        .render_area(area)
        .layer_count(1)
        .color_attachments(&color)
        .depth_attachment(&depth);
    let viewport = [vk::Viewport {
        x: 0.0,
        y: 0.0,
        width: extent.width as f32,
        height: extent.height as f32,
        min_depth: 0.0,
        max_depth: 1.0,
    }];
    let push = ForwardPush { view_proj: r.camera.view_proj.to_cols_array() };
    // SAFETY: `cmd` is recording outside a render pass; every handle outlives the frame; draw ranges come
    // from live meshes and the instance ranges were written by the batcher for this slot.
    unsafe {
        device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&barriers));
        device.cmd_begin_rendering(cmd, &rendering);
        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, r.pipelines.get(PipelineId::Forward));
        device.cmd_set_viewport(cmd, 0, &viewport);
        device.cmd_set_scissor(cmd, 0, &[area]);
        let layout = r.pipelines.forward_layout;
        device.cmd_push_constants(cmd, layout, vk::ShaderStageFlags::VERTEX, 0, as_bytes(&[push]));
        let buffers = [r.resources.vertex_buf.raw, r.batcher.ring.raw];
        device.cmd_bind_vertex_buffers(cmd, 0, &buffers, &[0, r.batcher.slot_offset(r.slot)]);
        device.cmd_bind_index_buffer(cmd, r.resources.index_buf.raw, 0, vk::IndexType::UINT32);
        let mut bound = vk::DescriptorSet::null();
        for b in r.batcher.batches() {
            if b.texture_set != bound {
                bound = b.texture_set;
                let point = vk::PipelineBindPoint::GRAPHICS;
                device.cmd_bind_descriptor_sets(cmd, point, layout, 0, &[bound], &[]);
            }
            device.cmd_draw_indexed(
                cmd,
                b.index_count,
                b.instance_count,
                b.first_index,
                b.vertex_offset,
                b.first_instance,
            );
        }
        device.cmd_end_rendering(cmd);
    }
}

/// Fullscreen tone, dither, quantize and nearest upscale into the output.
fn record_post(device: &Device, r: &FrameRecord<'_>) {
    let (cmd, out) = (r.cmd, r.output_extent);
    let internal = r.internal.color.extent;
    let rect = upscale_rect((internal.width, internal.height), (out.width, out.height));
    let to_read = [
        image_barrier(
            r.internal.color.raw,
            color_range(1, 1),
            COLOR_WRITE,
            (vk::PipelineStageFlags2::FRAGMENT_SHADER, vk::AccessFlags2::SHADER_SAMPLED_READ),
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        ),
        // COLOR_ATTACHMENT_OUTPUT chains with the acquire semaphore, COPY with a previous screenshot.
        image_barrier(
            r.output_image,
            color_range(1, 1),
            (vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags2::COPY, vk::AccessFlags2::NONE),
            COLOR_WRITE,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        ),
    ];
    let output_dst = if r.output_final == vk::ImageLayout::TRANSFER_SRC_OPTIMAL {
        (vk::PipelineStageFlags2::COPY, vk::AccessFlags2::TRANSFER_READ)
    } else {
        // The present semaphore does the rest.
        (vk::PipelineStageFlags2::NONE, vk::AccessFlags2::NONE)
    };
    let to_final = [image_barrier(
        r.output_image,
        color_range(1, 1),
        COLOR_WRITE,
        output_dst,
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        r.output_final,
    )];
    // Clearing gives the black letterbox bars.
    let color = [vk::RenderingAttachmentInfo::default()
        .image_view(r.output_view)
        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: [0.0, 0.0, 0.0, 1.0] } })];
    let rendering = vk::RenderingInfo::default()
        .render_area(vk::Rect2D { offset: vk::Offset2D::default(), extent: out })
        .layer_count(1)
        .color_attachments(&color);
    let viewport = [vk::Viewport {
        x: rect.x as f32,
        y: rect.y as f32,
        width: rect.width as f32,
        height: rect.height as f32,
        min_depth: 0.0,
        max_depth: 1.0,
    }];
    let scissor = [vk::Rect2D {
        offset: vk::Offset2D { x: rect.x as i32, y: rect.y as i32 },
        extent: vk::Extent2D { width: rect.width.min(out.width), height: rect.height.min(out.height) },
    }];
    let push = PostPush {
        exposure: r.post.exposure,
        color_steps: (r.post.color_levels.max(2) - 1) as f32,
        dither: r.post.dither,
    };
    // SAFETY: `cmd` is recording outside a render pass and every handle outlives the frame.
    unsafe {
        device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_read));
        device.cmd_begin_rendering(cmd, &rendering);
        let point = vk::PipelineBindPoint::GRAPHICS;
        device.cmd_bind_pipeline(cmd, point, r.pipelines.get(PipelineId::Post));
        device.cmd_set_viewport(cmd, 0, &viewport);
        device.cmd_set_scissor(cmd, 0, &scissor);
        let layout = r.pipelines.post_layout;
        device.cmd_bind_descriptor_sets(cmd, point, layout, 0, &[r.internal.set], &[]);
        device.cmd_push_constants(cmd, layout, vk::ShaderStageFlags::FRAGMENT, 0, as_bytes(&[push]));
        device.cmd_draw(cmd, 3, 1, 0, 0);
        device.cmd_end_rendering(cmd);
        device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_final));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upscale_rect_prefers_whole_scale_and_keeps_aspect() {
        let at = |w, h| {
            let r = upscale_rect((427, 240), (w, h));
            (r.x, r.y, r.width, r.height, r.integer_scale)
        };
        assert_eq!(at(427, 240), (0, 0, 427, 240, Some(1)));
        assert_eq!(at(854, 480), (0, 0, 854, 480, Some(2)));
        // One output pixel column is cut so that 720p gets exact 3x3 pixels.
        assert_eq!(at(1280, 720), (0, 0, 1281, 720, Some(3)));
        assert_eq!(at(1920, 1080), (106, 60, 1708, 960, Some(4)));
        // Bars at the sides, then above and below.
        assert_eq!(at(1600, 720), (159, 0, 1281, 720, Some(3)));
        assert_eq!(at(960, 720), (53, 120, 854, 480, Some(2)));
        // 1x would fill only 63%: exact fit instead.
        assert_eq!(at(800, 380), (62, 0, 676, 380, None));
        // Smaller than the internal image, down to one pixel.
        assert_eq!(at(200, 200), (0, 44, 200, 112, None));
        assert_eq!(at(1, 1), (0, 0, 1, 1, None));
    }
}
