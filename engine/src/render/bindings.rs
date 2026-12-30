//! The one descriptor set that all scene shaders use, with a copy per frame slot.

use ash::{Device, vk};

use crate::core::error::{EngineError, VkCtx};
use crate::render::FRAMES_IN_FLIGHT;
use crate::render::alloc::GpuBuffer;
use crate::render::context::VkContext;
use crate::render::light::{EnvTextures, Environment, FrameUniform};
use crate::render::resource::{CubemapHandle, LightmapHandle, ResourceStore, SkyTextureHandle};

/// What a set was last written with.
#[derive(Clone, Copy, PartialEq)]
struct Written {
    textures_version: u64,
    lightmap: Option<LightmapHandle>,
    cubemap: Option<CubemapHandle>,
    sky: Option<SkyTextureHandle>,
}

/// Buffers behind bindings 0, 1, 9 and 11, cut into one part per frame slot.
pub(crate) struct SlotBuffers<'a> {
    pub frame: &'a GpuBuffer,
    /// Bytes from one slot to the next.
    pub frame_stride: u64,
    pub instances: &'a GpuBuffer,
    pub instances_stride: u64,
    pub bones: &'a GpuBuffer,
    pub particles: &'a GpuBuffer,
}

pub(crate) struct SceneBindings {
    pub layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    /// One per slot, then one per slot for the picture in the mirrors if there are mirrors.
    sets: Vec<vk::DescriptorSet>,
    written: [Option<Written>; 2 * FRAMES_IN_FLIGHT],
    /// Reused, so that a rewrite during play does not allocate.
    infos: Vec<vk::DescriptorImageInfo>,
    nearest: vk::Sampler,
    /// Of material textures.
    texture: vk::Sampler,
    linear: vk::Sampler,
    sky: vk::Sampler,
    shadow: vk::Sampler,
    shadow_view: vk::ImageView,
}

const TEXTURES: u32 = 3;
/// Bindings 4 to 8: lightmap, its direction, shadow map, reflection, sky.
const SINGLE_IMAGES: u32 = 5;
const BONES: u32 = 9;
const SKIN: u32 = 10;
const PARTICLES: u32 = 11;
/// Depth of the 3D pass, for soft particles.
const DEPTH: u32 = 12;
/// The picture in the mirrors.
const MIRROR: u32 = 13;

impl SceneBindings {
    pub fn new(
        ctx: &VkContext,
        resources: &ResourceStore,
        buffers: &SlotBuffers<'_>,
        shadow_view: vk::ImageView,
        shadow_format: vk::Format,
        smooth_textures: bool,
        mirrors: bool,
    ) -> Result<Self, EngineError> {
        let device = &ctx.device;
        let texture_count = resources.texture_views.len() as u32;
        let slots = FRAMES_IN_FLIGHT as u32;
        let set_count = if mirrors { 2 * FRAMES_IN_FLIGHT } else { FRAMES_IN_FLIGHT };
        let sets_made = set_count as u32;
        let (uniform, storage, image) = (
            vk::DescriptorType::UNIFORM_BUFFER,
            vk::DescriptorType::STORAGE_BUFFER,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
        );
        let both = vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT;
        let binding = |i, ty, count, stages| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(i)
                .descriptor_type(ty)
                .descriptor_count(count)
                .stage_flags(stages)
        };
        let mut bindings =
            vec![binding(0, uniform, 1, both), binding(1, storage, 1, both), binding(2, storage, 1, both)];
        bindings.push(binding(TEXTURES, image, texture_count, vk::ShaderStageFlags::FRAGMENT));
        for i in 1..=SINGLE_IMAGES {
            // The vertex shader reads the sky for the fog color.
            bindings.push(binding(TEXTURES + i, image, 1, both));
        }
        for i in [BONES, SKIN, PARTICLES] {
            bindings.push(binding(i, storage, 1, vk::ShaderStageFlags::VERTEX));
        }
        for i in [DEPTH, MIRROR] {
            bindings.push(binding(i, image, 1, vk::ShaderStageFlags::FRAGMENT));
        }
        let layout_ci = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        let sizes = [
            vk::DescriptorPoolSize { ty: uniform, descriptor_count: sets_made },
            vk::DescriptorPoolSize { ty: storage, descriptor_count: 5 * sets_made },
            vk::DescriptorPoolSize { ty: image, descriptor_count: (texture_count + SINGLE_IMAGES + 2) * sets_made },
        ];
        let pool_ci = vk::DescriptorPoolCreateInfo::default().max_sets(sets_made).pool_sizes(&sizes);
        // SAFETY: valid device and create infos; the pool holds exactly these sets.
        let (layout, pool, sets) = unsafe {
            let layout = device.create_descriptor_set_layout(&layout_ci, None).ctx("vkCreateDescriptorSetLayout")?;
            let pool = device.create_descriptor_pool(&pool_ci, None).ctx("vkCreateDescriptorPool")?;
            let layouts = [layout; 2 * FRAMES_IN_FLIGHT];
            let set_ci =
                vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&layouts[..set_count]);
            (layout, pool, device.allocate_descriptor_sets(&set_ci).ctx("vkAllocateDescriptorSets")?)
        };

        let (near, lin) = (vk::Filter::NEAREST, vk::Filter::LINEAR);
        let (repeat, clamp) = (vk::SamplerAddressMode::REPEAT, vk::SamplerAddressMode::CLAMP_TO_EDGE);
        let sampler = |filter, u, v, compare: bool| {
            let ci = vk::SamplerCreateInfo::default()
                .mag_filter(filter)
                .min_filter(filter)
                .mipmap_mode(if filter == lin { vk::SamplerMipmapMode::LINEAR } else { vk::SamplerMipmapMode::NEAREST })
                .address_mode_u(u)
                .address_mode_v(v)
                .address_mode_w(clamp)
                .compare_enable(compare)
                .compare_op(vk::CompareOp::LESS_OR_EQUAL)
                .max_lod(vk::LOD_CLAMP_NONE);
            // SAFETY: valid device and create info.
            unsafe { device.create_sampler(&ci, None) }.ctx("vkCreateSampler")
        };
        let nearest = sampler(near, repeat, repeat, false)?;
        for (i, &set) in sets.iter().enumerate() {
            let slot = i as u64 % u64::from(slots);
            let part = |b: &GpuBuffer, offset, range| [vk::DescriptorBufferInfo { buffer: b.raw, offset, range }];
            let frame = part(buffers.frame, i as u64 * buffers.frame_stride, size_of::<FrameUniform>() as u64);
            let instances = part(buffers.instances, slot * buffers.instances_stride, buffers.instances_stride);
            let materials = part(&resources.material_buf, 0, vk::WHOLE_SIZE);
            let write = |i, ty, info| {
                vk::WriteDescriptorSet::default().dst_set(set).dst_binding(i).descriptor_type(ty).buffer_info(info)
            };
            let half = |b: &GpuBuffer| part(b, slot * (b.size / slots as u64), b.size / slots as u64);
            let (bones, particles) = (half(buffers.bones), half(buffers.particles));
            let skin = part(&resources.skin_buf, 0, vk::WHOLE_SIZE);
            let writes = [
                write(0, uniform, &frame),
                write(1, storage, &instances),
                write(2, storage, &materials),
                write(BONES, storage, &bones),
                write(SKIN, storage, &skin),
                write(PARTICLES, storage, &particles),
            ];
            // SAFETY: the set is new and the buffers live as long as the renderer.
            unsafe { device.update_descriptor_sets(&writes, &[]) };
        }

        // Filtering a shadow map blends four comparisons, which softens its edge for free where supported.
        let soft = ctx.format_supports(shadow_format, vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR);
        Ok(Self {
            layout,
            pool,
            sets,
            written: [None; 2 * FRAMES_IN_FLIGHT],
            infos: Vec::with_capacity((texture_count + SINGLE_IMAGES) as usize),
            nearest,
            texture: sampler(if smooth_textures { lin } else { near }, repeat, repeat, false)?,
            linear: sampler(lin, clamp, clamp, false)?,
            sky: sampler(lin, repeat, clamp, false)?,
            shadow: sampler(if soft { lin } else { near }, clamp, clamp, true)?,
            shadow_view,
        })
    }

    /// Images of the 3D size: depth, and the picture in the mirrors. `black` stands in for a missing picture, and
    /// inside of the picture itself. No frame may be in flight.
    pub fn set_targets(
        &self,
        device: &Device,
        depth: vk::ImageView,
        mirror: Option<vk::ImageView>,
        black: vk::ImageView,
    ) {
        for (i, &set) in self.sets.iter().enumerate() {
            let info = |sampler, view, layout| {
                [vk::DescriptorImageInfo::default().sampler(sampler).image_view(view).image_layout(layout)]
            };
            let mirror = mirror.filter(|_| i < FRAMES_IN_FLIGHT).unwrap_or(black);
            let depth = info(self.nearest, depth, vk::ImageLayout::DEPTH_READ_ONLY_OPTIMAL);
            let mirror = info(self.linear, mirror, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            let write = |binding, info| {
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(binding)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(info)
            };
            // SAFETY: the set is not in use and the views are live.
            unsafe { device.update_descriptor_sets(&[write(DEPTH, &depth), write(MIRROR, &mirror)], &[]) };
        }
    }

    pub fn set(&self, slot: usize) -> vk::DescriptorSet {
        self.sets[slot]
    }

    /// For the picture in the mirrors.
    pub fn mirror_set(&self, slot: usize) -> vk::DescriptorSet {
        self.sets[FRAMES_IN_FLIGHT + slot]
    }

    /// Points the set of `slot`, or its set for the mirrors, at the textures of this frame. The fence of `slot` must
    /// have been waited on.
    pub fn update(
        &mut self,
        device: &Device,
        slot: usize,
        in_mirror: bool,
        env: &Environment,
        resources: &ResourceStore,
    ) -> EnvTextures {
        let slot = slot + if in_mirror { FRAMES_IN_FLIGHT } else { 0 };
        let lightmap = env.lightmap.and_then(|h| resources.lightmaps.get(h));
        let cubemap = env.reflection.and_then(|h| resources.cubemaps.get(h));
        let sky = env.sky.and_then(|s| s.texture).and_then(|h| resources.skies.get(h));
        let used = EnvTextures {
            lightmap: lightmap.map(|l| (l.pages, l.direction.is_some())),
            lightmap_layers: lightmap.map_or(0, |l| l.layers),
            reflection_max_lod: cubemap.map(|c| (c.0.mips - 1) as f32),
            sky_max_lod: sky.map(|s| (s.0.mips - 1) as f32),
        };
        let wanted = Written {
            textures_version: resources.textures_version,
            // A stale handle counts as none, so the set never keeps a destroyed image.
            lightmap: env.lightmap.filter(|_| lightmap.is_some()),
            cubemap: env.reflection.filter(|_| cubemap.is_some()),
            sky: env.sky.and_then(|s| s.texture).filter(|_| sky.is_some()),
        };
        if self.written[slot] == Some(wanted) {
            return used;
        }
        self.written[slot] = Some(wanted);

        let white = resources.white.view;
        let info = |sampler, view| {
            vk::DescriptorImageInfo::default()
                .sampler(sampler)
                .image_view(view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
        };
        self.infos.clear();
        self.infos.extend(resources.texture_views.iter().map(|&view| info(self.texture, view)));
        self.infos.extend([
            info(self.linear, lightmap.map_or(white, |l| l.color.view)),
            info(self.linear, lightmap.and_then(|l| l.direction.as_ref()).map_or(white, |d| d.view)),
            info(self.shadow, self.shadow_view),
            info(self.linear, cubemap.map_or(resources.black_cube.view, |c| c.0.view)),
            info(self.sky, sky.map_or(resources.black_sky.view, |s| s.0.view)),
        ]);
        let (textures, single) = self.infos.split_at(resources.texture_views.len());
        let write = |i, infos| {
            vk::WriteDescriptorSet::default()
                .dst_set(self.sets[slot])
                .dst_binding(i)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(infos)
        };
        let writes: [_; 1 + SINGLE_IMAGES as usize] = std::array::from_fn(|i| {
            write(TEXTURES + i as u32, if i == 0 { textures } else { std::slice::from_ref(&single[i - 1]) })
        });
        // SAFETY: the GPU is done with this slot, and every view is live.
        unsafe { device.update_descriptor_sets(&writes, &[]) };
        used
    }

    /// The device must be idle.
    pub fn destroy(&self, device: &Device) {
        // SAFETY: device is idle and these handles are not used again.
        unsafe {
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_descriptor_set_layout(self.layout, None);
            for s in [self.nearest, self.texture, self.linear, self.sky, self.shadow] {
                device.destroy_sampler(s, None);
            }
        }
    }
}
