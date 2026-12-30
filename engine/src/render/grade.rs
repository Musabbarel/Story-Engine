//! Inputs of the tone pass: the bloom images and the color table, and the recording of the bloom chain.

use ash::{Device, vk};

use crate::core::error::{EngineError, VkCtx};
use crate::render::FRAMES_IN_FLIGHT;
use crate::render::alloc::{GpuAllocator, GpuImage, ImageDesc};
use crate::render::context::VkContext;
use crate::render::pass::{COLOR_WRITE, FRAGMENT_READ, FrameRecord, Fullscreen, color_range, image_barrier};
use crate::render::resource::{ColorTableHandle, ResourceStore};

/// Each image has half the side of the one before; the first has a quarter of the internal resolution. The glow is
/// the sum of the last two. Three from half the resolution on took 0.40 ms instead of 0.20 (GPU p99, Iris Xe) for a
/// slightly finer glow.
///
/// One more image for each doubling of 240 lines, so that the glow keeps its size on screen.
fn levels(height: u32) -> usize {
    2 + (height / 240).max(1).ilog2().min(MAX_LEVELS as u32 - 2) as usize
}
const MAX_LEVELS: usize = 6;

pub(crate) struct Grade {
    bloom: Vec<GpuImage>,
    sampler: vk::Sampler,
    /// One image, for the bloom steps.
    pool: vk::DescriptorPool,
    /// Read the 3D image, then each bloom image.
    sets: Vec<vk::DescriptorSet>,
    /// Bindings 0 to 2: 3D image, bloom, color table.
    pub tone_layout: vk::DescriptorSetLayout,
    tone_sets: Vec<vk::DescriptorSet>,
    /// Color table each tone set was last written with.
    written: [Option<ColorTableHandle>; FRAMES_IN_FLIGHT],
}

impl Grade {
    /// `single` = layout of a set with one image.
    pub fn new(
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        single: vk::DescriptorSetLayout,
        scene: &GpuImage,
        black: &GpuImage,
    ) -> Result<Self, EngineError> {
        let device = &ctx.device;
        let ty = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
        let bindings = [0, 1, 2].map(|i| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(i)
                .descriptor_type(ty)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT)
        });
        let layout_ci = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        let singles = MAX_LEVELS + 1;
        let sizes = [vk::DescriptorPoolSize { ty, descriptor_count: (singles + 3 * FRAMES_IN_FLIGHT) as u32 }];
        let pool_ci =
            vk::DescriptorPoolCreateInfo::default().max_sets((singles + FRAMES_IN_FLIGHT) as u32).pool_sizes(&sizes);
        let edge = vk::SamplerAddressMode::CLAMP_TO_EDGE;
        let sampler_ci = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .address_mode_u(edge)
            .address_mode_v(edge)
            .address_mode_w(edge);
        // SAFETY: valid device and create infos; the pool holds exactly these sets.
        let (sampler, tone_layout, pool, sets, tone_sets) = unsafe {
            let sampler = device.create_sampler(&sampler_ci, None).ctx("vkCreateSampler")?;
            let tone_layout =
                device.create_descriptor_set_layout(&layout_ci, None).ctx("vkCreateDescriptorSetLayout")?;
            let pool = device.create_descriptor_pool(&pool_ci, None).ctx("vkCreateDescriptorPool")?;
            let sets = |layouts: &[vk::DescriptorSetLayout]| {
                let ci = vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(layouts);
                device.allocate_descriptor_sets(&ci).ctx("vkAllocateDescriptorSets")
            };
            (sampler, tone_layout, pool, sets(&[single; MAX_LEVELS + 1])?, sets(&[tone_layout; FRAMES_IN_FLIGHT])?)
        };
        let bloom = Vec::new();
        let mut this = Self { bloom, sampler, pool, sets, tone_layout, tone_sets, written: [None; FRAMES_IN_FLIGHT] };
        this.tone_sets.iter().for_each(|&set| this.write(device, set, 2, black));
        this.resize(ctx, allocator, scene)?;
        Ok(this)
    }

    /// Makes the bloom images for this 3D image. The device must be idle.
    pub fn resize(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        scene: &GpuImage,
    ) -> Result<(), EngineError> {
        let device = &ctx.device;
        self.bloom.drain(..).for_each(|i| allocator.destroy_image(device, &i));
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
        for level in 0..levels(scene.extent.height) {
            let half = |v: u32| (v >> (level + 2)).max(1);
            let extent = vk::Extent2D { width: half(scene.extent.width), height: half(scene.extent.height) };
            self.bloom.push(allocator.create_image(device, &ImageDesc::target("bloom", extent, scene.format, usage))?);
        }
        for (&set, image) in self.sets.iter().zip([scene].into_iter().chain(&self.bloom)) {
            self.write(device, set, 0, image);
        }
        for &set in &self.tone_sets {
            self.write(device, set, 0, scene);
            self.write(device, set, 1, self.glow());
        }
        // Frames without bloom never touch the image, but the tone set still names this layout.
        let to_read = [image_barrier(
            self.glow().raw,
            color_range(1, 1),
            (vk::PipelineStageFlags2::NONE, vk::AccessFlags2::NONE),
            FRAGMENT_READ,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        )];
        // SAFETY: the image is new and unused.
        ctx.submit_oneshot(|d, cmd| unsafe {
            d.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_read));
        })
    }

    /// The image that the tone pass adds.
    fn glow(&self) -> &GpuImage {
        &self.bloom[self.bloom.len() - 2]
    }

    fn write(&self, device: &Device, set: vk::DescriptorSet, binding: u32, image: &GpuImage) {
        let info = [vk::DescriptorImageInfo::default()
            .sampler(self.sampler)
            .image_view(image.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let write = [vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(binding)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&info)];
        // SAFETY: the set is new, or its frame slot was waited for; all handles are live.
        unsafe { device.update_descriptor_sets(&write, &[]) };
    }

    /// Tone set of `slot`, whose fence must have been waited on. A stale table counts as none; the second value
    /// says whether there is one.
    pub fn tone_set(
        &mut self,
        device: &Device,
        slot: usize,
        table: Option<ColorTableHandle>,
        resources: &ResourceStore,
    ) -> (vk::DescriptorSet, bool) {
        let live = table.and_then(|h| Some((h, resources.color_tables.get(h)?)));
        if self.written[slot] != live.map(|l| l.0) {
            self.written[slot] = live.map(|l| l.0);
            self.write(device, self.tone_sets[slot], 2, live.map_or(&resources.black_table, |l| &l.1.0));
        }
        (self.tone_sets[slot], live.is_some())
    }

    /// Shrinks the bright parts step by step, then adds them up again. The 3D image must be readable.
    pub fn record_bloom(&self, device: &Device, r: &FrameRecord<'_>) {
        let (undefined, target, readable) = (
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        );
        let blend = (COLOR_WRITE.0, COLOR_WRITE.1 | vk::AccessFlags2::COLOR_ATTACHMENT_READ);
        let turn = |image: &GpuImage, old, new| {
            let (from, to) = if new == target { (FRAGMENT_READ, blend) } else { (COLOR_WRITE, FRAGMENT_READ) };
            let barrier = [image_barrier(image.raw, color_range(1, 1), from, to, old, new)];
            // SAFETY: the command buffer is recording outside a render pass and the image outlives the frame.
            unsafe {
                device.cmd_pipeline_barrier2(r.cmd, &vk::DependencyInfo::default().image_memory_barriers(&barrier));
            }
        };
        let step = |pipeline, source: usize, to: &GpuImage, keep| {
            let set = self.sets[source];
            Fullscreen { pipeline, set, view: to.view, extent: to.extent, rect: None, keep }.record(device, r, || {});
        };
        for (i, image) in self.bloom.iter().enumerate() {
            turn(image, undefined, target);
            step(r.pipelines.bloom_down[usize::from(i > 0)], i, image, false);
            turn(image, target, readable);
        }
        turn(self.glow(), readable, target);
        step(r.pipelines.bloom_up, self.bloom.len(), self.glow(), true);
        turn(self.glow(), target, readable);
    }

    /// The device must be idle.
    pub fn destroy(&self, device: &Device, allocator: &mut GpuAllocator) {
        self.bloom.iter().for_each(|i| allocator.destroy_image(device, i));
        // SAFETY: device is idle and these handles are not used again.
        unsafe {
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_descriptor_set_layout(self.tone_layout, None);
            device.destroy_sampler(self.sampler, None);
        }
    }
}
