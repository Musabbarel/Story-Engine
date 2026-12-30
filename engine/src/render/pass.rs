//! Render targets, upscale rectangle, and recording of the passes: shadow, forward, post.

use ash::{Device, vk};

use crate::core::error::{EngineError, VkCtx};
use crate::render::alloc::{GpuAllocator, GpuImage, ImageDesc, as_bytes};
use crate::render::context::VkContext;
use crate::render::grade::Grade;
use crate::render::level::Levels;
use crate::render::light::Environment;
use crate::render::material::FORWARD_VARIANTS;
use crate::render::overlay::UiPass;
use crate::render::pipeline::{Pipelines, PostPush, TONE_BLOOM, TONE_TABLE};
use crate::render::resource::ResourceStore;
use crate::render::submit::{Batch, Batcher, HELD_DEPTH};
use crate::render::{Bloom, PostSettings};
use crate::ui::Ui;

/// Where the internal image lands in the output, in output pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UpscaleRect {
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
pub(crate) fn upscale_rect(internal: (u32, u32), output: (u32, u32)) -> UpscaleRect {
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
    /// After tone, dither and color reduction. `None` when that step writes into the output itself.
    pub toned: Option<GpuImage>,
    /// The picture in the mirrors, with `RenderConfig::mirror_scale`. It uses a part of `depth`.
    pub mirror: Option<GpuImage>,
    mirror_scale: f32,
    sampler: vk::Sampler,
    pub set_layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    /// Reads `toned`.
    upscale_set: vk::DescriptorSet,
}

impl InternalTargets {
    /// `direct`: without `toned`.
    pub fn new(
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        size: (u32, u32),
        direct: bool,
        mirror_scale: f32,
    ) -> Result<Self, EngineError> {
        let device = &ctx.device;
        let [color, depth, toned, mirror] = Self::images(ctx, allocator, size, direct, mirror_scale)?;
        let (color, depth) = (color.expect("always made"), depth.expect("always made"));
        // Linear for the edge search of the anti-aliasing; the plain upscale reads whole texels.
        let edge = vk::SamplerAddressMode::CLAMP_TO_EDGE;
        let sampler_ci = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .address_mode_u(edge)
            .address_mode_v(edge);
        // SAFETY: valid device and create info.
        let sampler = unsafe { device.create_sampler(&sampler_ci, None) }.ctx("vkCreateSampler")?;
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
        // SAFETY: `pool` holds exactly this set.
        let upscale_set = unsafe { device.allocate_descriptor_sets(&set_ci) }.ctx("vkAllocateDescriptorSets")?[0];
        let this = Self { color, depth, toned, mirror, mirror_scale, sampler, set_layout, pool, upscale_set };
        this.write_set(device);
        Ok(this)
    }

    /// Replaces the images. The device must be idle.
    pub fn resize(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        size: (u32, u32),
    ) -> Result<(), EngineError> {
        let [color, depth, toned, mirror] =
            Self::images(ctx, allocator, size, self.toned.is_none(), self.mirror_scale)?;
        self.destroy_images(&ctx.device, allocator);
        (self.color, self.depth) = (color.expect("always made"), depth.expect("always made"));
        (self.toned, self.mirror) = (toned, mirror);
        self.write_set(&ctx.device);
        Ok(())
    }

    fn write_set(&self, device: &Device) {
        let Some(toned) = &self.toned else { return };
        let info = [vk::DescriptorImageInfo::default()
            .sampler(self.sampler)
            .image_view(toned.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let write = [vk::WriteDescriptorSet::default()
            .dst_set(self.upscale_set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&info)];
        // SAFETY: no frame in flight uses the set, and all handles are live.
        unsafe { device.update_descriptor_sets(&write, &[]) };
    }

    /// Color, depth, toned, mirror.
    fn images(
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        size: (u32, u32),
        direct: bool,
        mirror_scale: f32,
    ) -> Result<[Option<GpuImage>; 4], EngineError> {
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
                    vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                )
            },
        )?;

        let desc = ImageDesc::target(
            "toned",
            extent,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
        );
        let toned = if direct { None } else { Some(allocator.create_image(device, &desc)?) };
        if mirror_scale <= 0.0 {
            return Ok([Some(color), Some(depth), toned, None]);
        }
        let part = |v: u32| ((v as f32 * mirror_scale).round() as u32).clamp(1, v);
        let extent = vk::Extent2D { width: part(size.0), height: part(size.1) };
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
        let mirror = allocator.create_image(device, &ImageDesc::target("mirror", extent, hdr, usage))?;
        // Frames without a mirror in view never touch the image, but the descriptor still names this layout.
        let to_read = [image_barrier(
            mirror.raw,
            color_range(1, 1),
            (vk::PipelineStageFlags2::NONE, vk::AccessFlags2::NONE),
            FRAGMENT_READ,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        )];
        // SAFETY: the image is new and unused.
        ctx.submit_oneshot(|d, cmd| unsafe {
            d.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_read));
        })?;
        Ok([Some(color), Some(depth), toned, Some(mirror)])
    }

    fn destroy_images(&self, device: &Device, allocator: &mut GpuAllocator) {
        for image in
            [Some(&self.color), Some(&self.depth), self.toned.as_ref(), self.mirror.as_ref()].into_iter().flatten()
        {
            allocator.destroy_image(device, image);
        }
    }

    /// The device must be idle.
    pub fn destroy(&self, device: &Device, allocator: &mut GpuAllocator) {
        self.destroy_images(device, allocator);
        // SAFETY: device is idle and these handles are not used again.
        unsafe {
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_descriptor_set_layout(self.set_layout, None);
            device.destroy_sampler(self.sampler, None);
        }
    }
}

/// Square depth image, readable by shaders between frames.
pub(crate) fn shadow_map(ctx: &VkContext, allocator: &mut GpuAllocator, size: u32) -> Result<GpuImage, EngineError> {
    let usage = vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
    let extent = vk::Extent2D { width: size, height: size };
    let desc = ImageDesc {
        aspect: vk::ImageAspectFlags::DEPTH,
        ..ImageDesc::target("shadow map", extent, vk::Format::D32_SFLOAT, usage)
    };
    let image = allocator.create_image(&ctx.device, &desc)?;
    // Frames without a shadow never touch the image, but the descriptor still names this layout.
    let to_read = [image_barrier(
        image.raw,
        DEPTH_RANGE,
        (vk::PipelineStageFlags2::NONE, vk::AccessFlags2::NONE),
        FRAGMENT_READ,
        vk::ImageLayout::UNDEFINED,
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
    )];
    // SAFETY: the image is new and unused.
    ctx.submit_oneshot(|d, cmd| unsafe {
        d.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_read));
    })?;
    Ok(image)
}

/// Timestamps of a frame: start, shadow, mirror, engine materials, one per custom shader, sky and blobs, post, UI.
pub(crate) const fn queries_per_frame(custom_shaders: usize) -> u32 {
    7 + custom_shaders as u32
}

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
    pub scene_set: vk::DescriptorSet,
    /// Set, and pixels to draw (x, y, width, height), of the picture in the mirrors.
    pub mirror: Option<(vk::DescriptorSet, [u32; 4])>,
    pub env: &'a Environment,
    pub post: &'a PostSettings,
    pub shadow_map: &'a GpuImage,
    pub internal: &'a InternalTargets,
    pub pipelines: &'a Pipelines,
    pub resources: &'a ResourceStore,
    pub batcher: &'a Batcher,
    pub levels: &'a Levels,
    pub grade: &'a Grade,
    /// Input of the tone pass, and whether it has a color table.
    pub tone_set: (vk::DescriptorSet, bool),
    pub ui_pass: &'a UiPass,
    pub ui: Option<&'a Ui<'a>>,
    /// Particles written for this slot.
    pub particles: u32,
}

pub(crate) fn record_frame(device: &Device, r: &FrameRecord<'_>) -> Result<(), EngineError> {
    let cmd = r.cmd;
    let begin = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
    let custom_shaders = r.pipelines.forward.len() - FORWARD_VARIANTS.len();
    let count = queries_per_frame(custom_shaders);
    let first_query = r.slot as u32 * count;
    let stamp = |i: usize, stage: vk::PipelineStageFlags2| {
        if r.queries != vk::QueryPool::null() {
            // SAFETY: `cmd` is recording and the query was reset at the start of this command buffer.
            unsafe { device.cmd_write_timestamp2(cmd, stage, r.queries, first_query + i as u32) };
        }
    };
    // SAFETY: the fence of this slot was waited on, so `cmd`, its queries and its set are idle.
    unsafe {
        device.begin_command_buffer(cmd, &begin).ctx("vkBeginCommandBuffer")?;
        if r.queries != vk::QueryPool::null() {
            device.cmd_reset_query_pool(cmd, r.queries, first_query, count);
        }
        device.cmd_bind_vertex_buffers(cmd, 0, &[r.resources.vertex_buf.raw], &[0]);
        device.cmd_bind_index_buffer(cmd, r.resources.index_buf.raw, 0, vk::IndexType::UINT32);
    }
    bind_scene(device, r, r.scene_set);
    stamp(0, vk::PipelineStageFlags2::TOP_OF_PIPE);
    r.levels.record(device, cmd);
    if !r.batcher.shadow().is_empty() {
        record_shadow(device, r);
    }
    stamp(1, vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS);
    if let (Some((set, rect)), Some(image)) = (r.mirror, &r.internal.mirror) {
        bind_scene(device, r, set);
        record_mirror(device, r, image, rect);
        bind_scene(device, r, r.scene_set);
    }
    stamp(2, vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT);
    record_forward(device, r, |i| stamp(3 + i, vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT));
    record_post(device, r, || stamp(count as usize - 2, vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT));
    stamp(count as usize - 1, vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT);
    // SAFETY: `cmd` is recording and no render pass is open.
    unsafe { device.end_command_buffer(cmd) }.ctx("vkEndCommandBuffer")
}

const DEPTH_RANGE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::DEPTH,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};
pub(crate) const FRAGMENT_READ: Sync =
    (vk::PipelineStageFlags2::FRAGMENT_SHADER, vk::AccessFlags2::SHADER_SAMPLED_READ);
pub(crate) const COLOR_WRITE: Sync =
    (vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags2::COLOR_ATTACHMENT_WRITE);
const DEPTH_WRITE: Sync = (
    vk::PipelineStageFlags2::from_raw(
        vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS.as_raw() | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS.as_raw(),
    ),
    vk::AccessFlags2::from_raw(
        vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ.as_raw()
            | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE.as_raw(),
    ),
);

fn depth_attachment(view: vk::ImageView, store: vk::AttachmentStoreOp) -> vk::RenderingAttachmentInfo<'static> {
    vk::RenderingAttachmentInfo::default()
        .image_view(view)
        .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(store)
        .clear_value(vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: 1.0, stencil: 0 } })
}

fn set_area(device: &Device, cmd: vk::CommandBuffer, extent: vk::Extent2D, (min_depth, max_depth): (f32, f32)) {
    let viewport = [vk::Viewport {
        x: 0.0,
        y: 0.0,
        width: extent.width as f32,
        height: extent.height as f32,
        min_depth,
        max_depth,
    }];
    // SAFETY: `cmd` is recording.
    unsafe {
        device.cmd_set_viewport(cmd, 0, &viewport);
        device.cmd_set_scissor(cmd, 0, &[vk::Rect2D { offset: vk::Offset2D::default(), extent }]);
    }
}

fn bind_scene(device: &Device, r: &FrameRecord<'_>, set: vk::DescriptorSet) {
    let (point, layout) = (vk::PipelineBindPoint::GRAPHICS, r.pipelines.scene_layout);
    // SAFETY: `cmd` is recording, and the set belongs to this slot.
    unsafe { device.cmd_bind_descriptor_sets(r.cmd, point, layout, 0, &[set], &[]) };
}

fn bind(device: &Device, cmd: vk::CommandBuffer, pipeline: vk::Pipeline) {
    // SAFETY: `cmd` is recording and the pipeline is live.
    unsafe { device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline) };
}

/// What a pass does with the side a triangle shows.
#[derive(Clone, Copy, PartialEq)]
enum Facing {
    /// Draws both.
    Any,
    Normal,
    /// The view is a mirror image.
    Flipped,
}

/// Draws batches of one pipeline.
fn draw_batches(device: &Device, cmd: vk::CommandBuffer, batches: &[Batch], facing: Facing) {
    let mut state = None;
    for b in batches {
        if state != Some((b.double_sided, b.mirrored)) {
            state = Some((b.double_sided, b.mirrored));
            let sides = if facing != Facing::Any && !b.double_sided {
                vk::CullModeFlags::BACK
            } else {
                vk::CullModeFlags::NONE
            };
            // Mirroring turns counter-clockwise triangles clockwise.
            let front = if b.mirrored != (facing == Facing::Flipped) {
                vk::FrontFace::CLOCKWISE
            } else {
                vk::FrontFace::COUNTER_CLOCKWISE
            };
            // SAFETY: `cmd` is recording.
            unsafe {
                device.cmd_set_cull_mode(cmd, sides);
                device.cmd_set_front_face(cmd, front);
            }
        }
        // SAFETY: a render pass with a matching pipeline is open; ranges come from live meshes, and the
        // batcher wrote these instances for this slot.
        unsafe {
            device.cmd_draw_indexed(
                cmd,
                b.index_count,
                b.instance_count,
                b.first_index,
                b.vertex_offset,
                b.first_instance,
            );
        }
    }
}

/// Splits off the leading batches of pipeline `p`. Batches are sorted by pipeline.
fn take_pipeline<'a>(batches: &mut &'a [Batch], p: usize) -> &'a [Batch] {
    let (now, rest) = batches.split_at(batches.partition_point(|b| b.pipeline as usize <= p));
    *batches = rest;
    now
}

/// Depth of the shadow casters, seen from the light.
fn record_shadow(device: &Device, r: &FrameRecord<'_>) {
    let (cmd, map) = (r.cmd, r.shadow_map);
    let to_write = [image_barrier(
        map.raw,
        DEPTH_RANGE,
        (vk::PipelineStageFlags2::FRAGMENT_SHADER, vk::AccessFlags2::NONE),
        DEPTH_WRITE,
        vk::ImageLayout::UNDEFINED,
        vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
    )];
    let to_read = [image_barrier(
        map.raw,
        DEPTH_RANGE,
        DEPTH_WRITE,
        FRAGMENT_READ,
        vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
    )];
    let depth = depth_attachment(map.view, vk::AttachmentStoreOp::STORE);
    let rendering = vk::RenderingInfo::default()
        .render_area(vk::Rect2D { offset: vk::Offset2D::default(), extent: map.extent })
        .layer_count(1)
        .depth_attachment(&depth);
    // SAFETY: `cmd` is recording outside a render pass and the image outlives the frame.
    unsafe {
        device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_write));
        device.cmd_begin_rendering(cmd, &rendering);
    }
    set_area(device, cmd, map.extent, (0.0, 1.0));
    let mut batches = r.batcher.shadow();
    for (p, &pipeline) in r.pipelines.shadow.iter().enumerate() {
        let now = take_pipeline(&mut batches, p);
        if !now.is_empty() {
            bind(device, cmd, pipeline);
            draw_batches(device, cmd, now, Facing::Any);
        }
    }
    // SAFETY: the render pass opened above is still open.
    unsafe {
        device.cmd_end_rendering(cmd);
        device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_read));
    }
}

/// Batches of forward pipeline `p`.
fn draw_forward(device: &Device, r: &FrameRecord<'_>, p: usize, batches: &[Batch], facing: Facing) {
    if batches.is_empty() {
        return;
    }
    if FORWARD_VARIANTS.get(p).is_some_and(|v| v.depth_first) {
        bind(device, r.cmd, r.pipelines.alpha_depth);
        draw_batches(device, r.cmd, batches, facing);
    }
    bind(device, r.cmd, r.pipelines.forward[p]);
    draw_batches(device, r.cmd, batches, facing);
}

/// The scene as the mirror shows it, into the part of `image` that the mirror covers on screen.
fn record_mirror(device: &Device, r: &FrameRecord<'_>, image: &GpuImage, [x, y, width, height]: [u32; 4]) {
    let cmd = r.cmd;
    let (undefined, target, readable) = (
        vk::ImageLayout::UNDEFINED,
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
    );
    // Glass blends with the color.
    let blend = (COLOR_WRITE.0, COLOR_WRITE.1 | vk::AccessFlags2::COLOR_ATTACHMENT_READ);
    let read_before = (vk::PipelineStageFlags2::FRAGMENT_SHADER, vk::AccessFlags2::NONE);
    let to_write = [
        image_barrier(image.raw, color_range(1, 1), read_before, blend, undefined, target),
        image_barrier(
            r.internal.depth.raw,
            DEPTH_RANGE,
            (DEPTH_WRITE.0 | vk::PipelineStageFlags2::FRAGMENT_SHADER, DEPTH_WRITE.1),
            DEPTH_WRITE,
            undefined,
            vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
        ),
    ];
    let to_read = [image_barrier(image.raw, color_range(1, 1), COLOR_WRITE, FRAGMENT_READ, target, readable)];
    let area = vk::Rect2D { offset: vk::Offset2D { x: x as i32, y: y as i32 }, extent: vk::Extent2D { width, height } };
    let clear = vk::ClearColorValue { float32: r.env.background.extend(1.0).to_array() };
    let color = [vk::RenderingAttachmentInfo::default()
        .image_view(image.view)
        .image_layout(target)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .clear_value(vk::ClearValue { color: clear })];
    let depth = depth_attachment(r.internal.depth.view, vk::AttachmentStoreOp::DONT_CARE);
    let rendering = vk::RenderingInfo::default()
        .render_area(area)
        .layer_count(1)
        .color_attachments(&color)
        .depth_attachment(&depth);
    // SAFETY: `cmd` is recording outside a render pass, both images outlive the frame, and the area lies in both:
    // the picture is at most as large as the 3D image.
    unsafe {
        device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_write));
        device.cmd_begin_rendering(cmd, &rendering);
    }
    set_area(device, cmd, image.extent, (0.0, 1.0));
    // SAFETY: `cmd` is recording.
    unsafe { device.cmd_set_scissor(cmd, 0, &[area]) };
    let mut batches = r.batcher.mirror.batches.as_slice();
    for p in 0..r.pipelines.forward.len() {
        draw_forward(device, r, p, take_pipeline(&mut batches, p), Facing::Flipped);
    }
    if r.env.sky.is_some() {
        bind(device, cmd, r.pipelines.sky);
        // SAFETY: a render pass with a matching pipeline is open; the shader makes its own vertices.
        unsafe { device.cmd_draw(cmd, 3, 1, 0, 0) };
    }
    if !r.batcher.mirror_glass.is_empty() {
        bind(device, cmd, r.pipelines.glass);
        draw_batches(device, cmd, &r.batcher.mirror_glass, Facing::Flipped);
    }
    // SAFETY: the render pass opened above is still open.
    unsafe {
        device.cmd_end_rendering(cmd);
        device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_read));
    }
}

/// 3D scene at internal resolution. Calls `done(i)` after the engine materials (0), after each custom
/// shader (1..), and after sky and blobs.
fn record_forward(device: &Device, r: &FrameRecord<'_>, done: impl Fn(usize)) {
    let (cmd, extent) = (r.cmd, r.internal.color.extent);
    // Blob shadows read the color they darken.
    let color_use = (COLOR_WRITE.0, COLOR_WRITE.1 | vk::AccessFlags2::COLOR_ATTACHMENT_READ);
    let barriers = [
        // Waits for the previous frame's post pass to finish reading.
        image_barrier(
            r.internal.color.raw,
            color_range(1, 1),
            (vk::PipelineStageFlags2::FRAGMENT_SHADER, vk::AccessFlags2::NONE),
            color_use,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        ),
        image_barrier(
            r.internal.depth.raw,
            DEPTH_RANGE,
            // The fragment shader of the particles read it.
            (DEPTH_WRITE.0 | vk::PipelineStageFlags2::FRAGMENT_SHADER, DEPTH_WRITE.1),
            DEPTH_WRITE,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
        ),
    ];
    let clear = vk::ClearColorValue { float32: r.env.background.extend(1.0).to_array() };
    let color = [vk::RenderingAttachmentInfo::default()
        .image_view(r.internal.color.view)
        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .clear_value(vk::ClearValue { color: clear })];
    let keep = if r.particles > 0 { vk::AttachmentStoreOp::STORE } else { vk::AttachmentStoreOp::DONT_CARE };
    let depth = depth_attachment(r.internal.depth.view, keep);
    let rendering = vk::RenderingInfo::default()
        .render_area(vk::Rect2D { offset: vk::Offset2D::default(), extent })
        .layer_count(1)
        .color_attachments(&color)
        .depth_attachment(&depth);
    // SAFETY: `cmd` is recording outside a render pass and the images outlive the frame.
    unsafe {
        device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&barriers));
        device.cmd_begin_rendering(cmd, &rendering);
    }
    let (held, mut batches) = r.batcher.forward().split_at(r.batcher.forward().partition_point(|b| b.held));
    if !held.is_empty() {
        set_area(device, cmd, extent, (0.0, HELD_DEPTH));
        let mut held = held;
        for p in 0..r.pipelines.forward.len() {
            draw_forward(device, r, p, take_pipeline(&mut held, p), Facing::Normal);
        }
    }
    set_area(device, cmd, extent, (HELD_DEPTH, 1.0));
    let engine_pipelines = FORWARD_VARIANTS.len();
    for p in 0..r.pipelines.forward.len() {
        draw_forward(device, r, p, take_pipeline(&mut batches, p), Facing::Normal);
        if p + 1 >= engine_pipelines {
            done(p + 1 - engine_pipelines);
        }
    }
    if r.env.sky.is_some() {
        bind(device, cmd, r.pipelines.sky);
        // SAFETY: a render pass with a matching pipeline is open; the shader makes its own vertices.
        unsafe { device.cmd_draw(cmd, 3, 1, 0, 0) };
    }
    let (first, count) = r.batcher.blobs;
    if count > 0 {
        bind(device, cmd, r.pipelines.blob);
        // SAFETY: as above, and the batcher wrote these instances for this slot.
        unsafe { device.cmd_draw(cmd, 6, count, 0, first) };
    }
    if r.particles == 0 {
        record_glass(device, r);
    }
    // SAFETY: the render pass opened above is still open.
    unsafe { device.cmd_end_rendering(cmd) };
    if r.particles > 0 {
        record_particles(device, r);
    }
    done(r.pipelines.forward.len() - engine_pipelines + 1);
}

/// A pass of its own, because it reads the depth that the pass before wrote.
fn record_particles(device: &Device, r: &FrameRecord<'_>) {
    let (cmd, extent) = (r.cmd, r.internal.color.extent);
    let read_only = vk::ImageLayout::DEPTH_READ_ONLY_OPTIMAL;
    let read = (DEPTH_WRITE.0 | FRAGMENT_READ.0, vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ | FRAGMENT_READ.1);
    let attachment = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
    let blend = (COLOR_WRITE.0, COLOR_WRITE.1 | vk::AccessFlags2::COLOR_ATTACHMENT_READ);
    let from = vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL;
    let barriers = [
        image_barrier(r.internal.depth.raw, DEPTH_RANGE, DEPTH_WRITE, read, from, read_only),
        image_barrier(r.internal.color.raw, color_range(1, 1), COLOR_WRITE, blend, attachment, attachment),
    ];
    let color = [vk::RenderingAttachmentInfo::default()
        .image_view(r.internal.color.view)
        .image_layout(attachment)
        .load_op(vk::AttachmentLoadOp::LOAD)
        .store_op(vk::AttachmentStoreOp::STORE)];
    let depth = vk::RenderingAttachmentInfo::default()
        .image_view(r.internal.depth.view)
        .image_layout(read_only)
        .load_op(vk::AttachmentLoadOp::LOAD)
        .store_op(vk::AttachmentStoreOp::NONE);
    let rendering = vk::RenderingInfo::default()
        .render_area(vk::Rect2D { offset: vk::Offset2D::default(), extent })
        .layer_count(1)
        .color_attachments(&color)
        .depth_attachment(&depth);
    // SAFETY: `cmd` is recording outside a render pass, and the images outlive the frame. The viewport of the 3D pass still holds.
    unsafe {
        device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&barriers));
        device.cmd_begin_rendering(cmd, &rendering);
    }
    record_glass(device, r);
    // SAFETY: the render pass opened above is still open.
    unsafe { device.cmd_end_rendering(cmd) };
}

/// Glass and particles, far to near, into the open render pass; held glass last.
fn record_glass(device: &Device, r: &FrameRecord<'_>) {
    let (cmd, extent) = (r.cmd, r.internal.color.extent);
    let mut done = 0;
    let mut particles_up_to = |end: u32| {
        if end > done {
            bind(device, cmd, r.pipelines.particles);
            // SAFETY: a render pass with a matching pipeline is open, and `draw` wrote these particles.
            unsafe { device.cmd_draw(cmd, 6, end - done, 0, done) };
            done = end;
        }
    };
    let glass = &r.batcher.glass;
    let (scene, held) = glass.split_at(glass.partition_point(|b| !b.held));
    for b in scene {
        particles_up_to(b.particles_before);
        bind(device, cmd, r.pipelines.glass);
        draw_batches(device, cmd, std::slice::from_ref(b), Facing::Normal);
    }
    particles_up_to(r.particles);
    if !held.is_empty() {
        set_area(device, cmd, extent, (0.0, HELD_DEPTH));
        bind(device, cmd, r.pipelines.glass);
        draw_batches(device, cmd, held, Facing::Normal);
    }
}

/// Triangle over the whole of an image, in a render pass of its own.
pub(crate) struct Fullscreen {
    pub pipeline: vk::Pipeline,
    pub set: vk::DescriptorSet,
    pub view: vk::ImageView,
    pub extent: vk::Extent2D,
    /// Part to fill; the rest becomes black. `None` = everything.
    pub rect: Option<UpscaleRect>,
    /// Keeps what is in the image.
    pub keep: bool,
}

impl Fullscreen {
    /// `after` records into the same render pass.
    pub fn record(&self, device: &Device, r: &FrameRecord<'_>, after: impl FnOnce()) {
        let (cmd, out) = (r.cmd, self.extent);
        let whole = UpscaleRect { x: 0, y: 0, width: out.width, height: out.height, integer_scale: None };
        let rect = self.rect.unwrap_or(whole);
        let covered = rect.width >= out.width && rect.height >= out.height;
        // Black bars where the picture does not reach. A clear at load is cheaper than drawing them, and none at all
        // is cheaper still.
        let load = match () {
            () if self.keep => vk::AttachmentLoadOp::LOAD,
            () if covered => vk::AttachmentLoadOp::DONT_CARE,
            () => vk::AttachmentLoadOp::CLEAR,
        };
        let color = [vk::RenderingAttachmentInfo::default()
            .image_view(self.view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(load)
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
        let bloom = r.post.bloom.unwrap_or(Bloom { threshold: 0.0, intensity: 0.0 });
        let push = PostPush {
            exposure: r.post.exposure,
            color_steps: (r.post.color_levels.max(2) - 1) as f32,
            dither: r.post.dither,
            bloom_threshold: bloom.threshold,
            bloom_intensity: bloom.intensity,
        };
        let tone = r.pipelines.tone.contains(&self.pipeline);
        let layout = if tone { r.pipelines.tone_layout } else { r.pipelines.post_layout };
        bind(device, cmd, self.pipeline);
        // SAFETY: `cmd` is recording outside a render pass, every handle outlives the frame, and `PostPush` has
        // no padding.
        unsafe {
            device.cmd_begin_rendering(cmd, &rendering);
            device.cmd_set_viewport(cmd, 0, &viewport);
            device.cmd_set_scissor(cmd, 0, &scissor);
            device.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, layout, 0, &[self.set], &[]);
            device.cmd_push_constants(cmd, layout, vk::ShaderStageFlags::FRAGMENT, 0, as_bytes(&[push]));
            device.cmd_draw(cmd, 3, 1, 0, 0);
        }
        after();
        // SAFETY: the render pass opened above is still open.
        unsafe { device.cmd_end_rendering(cmd) };
    }
}

/// Bloom, tone, dither and color reduction at internal resolution, upscale into the output, `done`, UI. Without
/// a `toned` image the internal size is that of the output, and the tone step writes there.
fn record_post(device: &Device, r: &FrameRecord<'_>, done: impl FnOnce()) {
    let internal = r.internal.color.extent;
    let size = (internal.width, internal.height);
    let barrier = |image, src, dst, old, new| image_barrier(image, color_range(1, 1), src, dst, old, new);
    let pipeline_barrier = |barriers: &[vk::ImageMemoryBarrier2<'_>]| {
        // SAFETY: `cmd` is recording outside a render pass and the images outlive the frame.
        unsafe {
            device.cmd_pipeline_barrier2(r.cmd, &vk::DependencyInfo::default().image_memory_barriers(barriers));
        }
    };
    let (undefined, target, readable) = (
        vk::ImageLayout::UNDEFINED,
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
    );
    let scene = barrier(r.internal.color.raw, COLOR_WRITE, FRAGMENT_READ, target, readable);
    // COLOR_ATTACHMENT_OUTPUT chains with the acquire semaphore, COPY with a previous screenshot.
    let output = barrier(
        r.output_image,
        (vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags2::COPY, vk::AccessFlags2::NONE),
        COLOR_WRITE,
        undefined,
        target,
    );
    let overlay = || {
        done();
        if let Some(ui) = r.ui {
            r.ui_pass.record(device, r.cmd, r.slot, r.pipelines, r.output_extent, ui);
        }
    };
    let tone = |view, extent, after: &mut dyn FnMut()| {
        let (set, has_table) = r.tone_set;
        if r.post.bloom.is_some() {
            r.grade.record_bloom(device, r);
        }
        let options = usize::from(r.post.bloom.is_some()) * TONE_BLOOM + usize::from(has_table) * TONE_TABLE;
        let pipeline = r.pipelines.tone[options];
        Fullscreen { pipeline, set, view, extent, rect: None, keep: false }.record(device, r, after);
    };
    if let Some(toned) = &r.internal.toned {
        // Waits for the previous frame's upscale to finish reading.
        let read_before = (vk::PipelineStageFlags2::FRAGMENT_SHADER, vk::AccessFlags2::NONE);
        pipeline_barrier(&[scene, barrier(toned.raw, read_before, COLOR_WRITE, undefined, target)]);
        tone(toned.view, internal, &mut || {});
        pipeline_barrier(&[barrier(toned.raw, COLOR_WRITE, FRAGMENT_READ, target, readable), output]);
        let upscale = Fullscreen {
            pipeline: r.pipelines.upscale,
            set: r.internal.upscale_set,
            view: r.output_view,
            extent: r.output_extent,
            rect: Some(upscale_rect(size, (r.output_extent.width, r.output_extent.height))),
            keep: false,
        };
        upscale.record(device, r, overlay);
    } else {
        pipeline_barrier(&[scene, output]);
        let mut overlay = Some(overlay);
        tone(r.output_view, r.output_extent, &mut || {
            if let Some(overlay) = overlay.take() {
                overlay();
            }
        });
    }
    let output_dst = if r.output_final == vk::ImageLayout::TRANSFER_SRC_OPTIMAL {
        (vk::PipelineStageFlags2::COPY, vk::AccessFlags2::TRANSFER_READ)
    } else {
        // The present semaphore does the rest.
        (vk::PipelineStageFlags2::NONE, vk::AccessFlags2::NONE)
    };
    pipeline_barrier(&[barrier(r.output_image, COLOR_WRITE, output_dst, target, r.output_final)]);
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
