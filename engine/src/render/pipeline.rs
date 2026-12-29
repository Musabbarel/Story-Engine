//! The fixed list of graphics pipelines, all built at load, and the pipeline cache file.

use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;

use ash::{Device, vk};

use crate::core::error::{self, AngineError, VkCtx};
use crate::render::context::VkContext;
use crate::render::resource::Vertex;
use crate::render::submit::GpuInstance;

macro_rules! spv {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".spv"))
    };
}

#[derive(Clone, Copy)]
pub(crate) enum PipelineId {
    Forward,
    Post,
}
const PIPELINE_COUNT: usize = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ForwardPush {
    pub view_proj: [f32; 16],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PostPush {
    pub exposure: f32,
    pub color_steps: f32,
    pub dither: f32,
}

pub(crate) struct PipelineDesc<'a> {
    pub name: &'a str,
    pub vert: &'a [u8],
    pub frag: &'a [u8],
    pub layout: vk::PipelineLayout,
    pub bindings: &'a [vk::VertexInputBindingDescription],
    pub attributes: &'a [vk::VertexInputAttributeDescription],
    pub cull: vk::CullModeFlags,
    pub color: vk::Format,
    /// Depth test and write, when present.
    pub depth: Option<vk::Format>,
}

pub(crate) struct Formats {
    pub internal_color: vk::Format,
    pub internal_depth: vk::Format,
    pub output: vk::Format,
}

pub(crate) struct Pipelines {
    cache: vk::PipelineCache,
    pub forward_layout: vk::PipelineLayout,
    pub post_layout: vk::PipelineLayout,
    list: [vk::Pipeline; PIPELINE_COUNT],
    /// Set once loading is done: any later `create` is refused and counted.
    locked: bool,
    pub late_attempts: u64,
}

impl Pipelines {
    pub fn load(
        ctx: &VkContext,
        texture_layout: vk::DescriptorSetLayout,
        post_set_layout: vk::DescriptorSetLayout,
        formats: &Formats,
        cache_path: Option<&Path>,
    ) -> Result<Self, AngineError> {
        let device = &ctx.device;
        let old = cache_path.and_then(|p| read_cache(p, &ctx.phys_props)).unwrap_or_default();
        let cache_ci = vk::PipelineCacheCreateInfo::default().initial_data(&old);
        // SAFETY: valid device; `old` is empty or passed the checksum and device header check.
        let cache = unsafe { device.create_pipeline_cache(&cache_ci, None) }.ctx("vkCreatePipelineCache")?;
        let layout = |set, stage, size: usize| {
            let (sets, push) = ([set], [vk::PushConstantRange { stage_flags: stage, offset: 0, size: size as u32 }]);
            let ci = vk::PipelineLayoutCreateInfo::default().set_layouts(&sets).push_constant_ranges(&push);
            // SAFETY: valid device and set layout; push ranges are below the guaranteed 128 bytes.
            unsafe { device.create_pipeline_layout(&ci, None) }.ctx("vkCreatePipelineLayout")
        };
        let forward_layout = layout(texture_layout, vk::ShaderStageFlags::VERTEX, size_of::<ForwardPush>())?;
        let post_layout = layout(post_set_layout, vk::ShaderStageFlags::FRAGMENT, size_of::<PostPush>())?;

        let mut this = Self {
            cache,
            forward_layout,
            post_layout,
            list: [vk::Pipeline::null(); PIPELINE_COUNT],
            locked: false,
            late_attempts: 0,
        };
        let bindings = [
            vk::VertexInputBindingDescription {
                binding: 0,
                stride: size_of::<Vertex>() as u32,
                input_rate: vk::VertexInputRate::VERTEX,
            },
            vk::VertexInputBindingDescription {
                binding: 1,
                stride: size_of::<GpuInstance>() as u32,
                input_rate: vk::VertexInputRate::INSTANCE,
            },
        ];
        let attr = |location, binding, format, offset| vk::VertexInputAttributeDescription {
            location,
            binding,
            format,
            offset,
        };
        let attributes = [
            attr(0, 0, vk::Format::R32G32B32_SFLOAT, 0),
            attr(1, 0, vk::Format::R8G8B8A8_SNORM, 12),
            attr(2, 0, vk::Format::R16G16_SFLOAT, 16),
            attr(4, 1, vk::Format::R32G32B32A32_SFLOAT, 0),
            attr(5, 1, vk::Format::R32G32B32A32_SFLOAT, 16),
            attr(6, 1, vk::Format::R32G32B32A32_SFLOAT, 32),
            attr(7, 1, vk::Format::R32G32B32A32_UINT, 48),
        ];
        // The one list of pipelines, in `PipelineId` order. Add new ones here.
        let list = [
            PipelineDesc {
                name: "forward",
                vert: spv!("forward.vert"),
                frag: spv!("forward.frag"),
                layout: forward_layout,
                bindings: &bindings,
                attributes: &attributes,
                cull: vk::CullModeFlags::BACK,
                color: formats.internal_color,
                depth: Some(formats.internal_depth),
            },
            PipelineDesc {
                name: "post",
                vert: spv!("post.vert"),
                frag: spv!("post.frag"),
                layout: post_layout,
                bindings: &[],
                attributes: &[],
                cull: vk::CullModeFlags::NONE,
                color: formats.output,
                depth: None,
            },
        ];
        for (i, desc) in list.iter().enumerate() {
            this.list[i] = this.create(device, desc)?;
        }
        this.locked = true;

        if let Some(path) = cache_path {
            // SAFETY: `cache` is live.
            let new = unsafe { device.get_pipeline_cache_data(cache) }.ctx("vkGetPipelineCacheData")?;
            // Losing the cache only costs load time, so a failed write is a note, not an error.
            if new != old
                && let Err(e) = write_atomic(path, &seal(&new))
            {
                eprintln!("note: pipeline cache {} not saved: {e}", path.display());
            }
        }
        Ok(this)
    }

    pub fn get(&self, id: PipelineId) -> vk::Pipeline {
        self.list[id as usize]
    }

    /// The only place that creates pipelines. Refuses once loading is done.
    pub fn create(&mut self, device: &Device, d: &PipelineDesc<'_>) -> Result<vk::Pipeline, AngineError> {
        if self.locked {
            self.late_attempts += 1;
            return Err(AngineError::new(error::PIPELINE_AFTER_LOAD, d.name, "created after load", "created at load"));
        }
        let module = |spv: &[u8]| {
            let words = ash::util::read_spv(&mut Cursor::new(spv)).expect("build.rs output is SPIR-V");
            // SAFETY: valid device; `words` is SPIR-V compiled by glslc.
            unsafe { device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None) }
                .ctx("vkCreateShaderModule")
        };
        let (vert, frag) = (module(d.vert)?, module(d.frag)?);
        let stage =
            |stage, module| vk::PipelineShaderStageCreateInfo::default().stage(stage).module(module).name(c"main");
        let stages = [stage(vk::ShaderStageFlags::VERTEX, vert), stage(vk::ShaderStageFlags::FRAGMENT, frag)];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(d.bindings)
            .vertex_attribute_descriptions(d.attributes);
        let assembly =
            vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .cull_mode(d.cull)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let samples =
            vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let depth = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(d.depth.is_some())
            .depth_write_enable(d.depth.is_some())
            .depth_compare_op(vk::CompareOp::LESS);
        let blend_att =
            [vk::PipelineColorBlendAttachmentState::default().color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
        let dynamic = vk::PipelineDynamicStateCreateInfo::default()
            .dynamic_states(&[vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR]);
        let colors = [d.color];
        let mut rendering = vk::PipelineRenderingCreateInfo::default()
            .color_attachment_formats(&colors)
            .depth_attachment_format(d.depth.unwrap_or(vk::Format::UNDEFINED));
        let info = [vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&samples)
            .depth_stencil_state(&depth)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(d.layout)
            .push_next(&mut rendering)];
        // SAFETY: every create info struct outlives the call; modules are unused after it.
        let built = unsafe {
            let r = device.create_graphics_pipelines(self.cache, &info, None);
            device.destroy_shader_module(vert, None);
            device.destroy_shader_module(frag, None);
            r
        };
        built.map(|p| p[0]).map_err(|(_, r)| AngineError::vulkan(&format!("vkCreateGraphicsPipelines {}", d.name), r))
    }

    /// The device must be idle.
    pub fn destroy(&mut self, device: &Device) {
        // SAFETY: device is idle and these handles are not used again.
        unsafe {
            for p in self.list {
                device.destroy_pipeline(p, None);
            }
            device.destroy_pipeline_layout(self.post_layout, None);
            device.destroy_pipeline_layout(self.forward_layout, None);
            device.destroy_pipeline_cache(self.cache, None);
        }
    }
}

// ------------------------------------------------------------- cache file
//
// File = magic, FNV-1a 64 of the payload, payload. Drivers check the payload header themselves, but
// not every driver survives a damaged body, hence the checksum.

const MAGIC: &[u8; 8] = b"ANGPC001";

fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn seal(payload: &[u8]) -> Vec<u8> {
    [MAGIC, &fnv1a64(payload).to_le_bytes(), payload].concat()
}

/// Payload of a cache file made by this exact GPU and driver, or `None`.
fn unseal<'a>(file: &'a [u8], gpu: &vk::PhysicalDeviceProperties) -> Option<&'a [u8]> {
    let rest = file.strip_prefix(MAGIC)?;
    let (hash, payload) = rest.split_first_chunk::<8>()?;
    if u64::from_le_bytes(*hash) != fnv1a64(payload) {
        return None;
    }
    // VkPipelineCacheHeaderVersionOne: size, version, vendor, device, uuid.
    let word = |i: usize| payload.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")));
    let version = vk::PipelineCacheHeaderVersion::ONE.as_raw() as u32;
    let ok = word(0)? >= 32
        && word(1)? == version
        && word(2)? == gpu.vendor_id
        && word(3)? == gpu.device_id
        && payload.get(16..32)? == gpu.pipeline_cache_uuid;
    ok.then_some(payload)
}

fn read_cache(path: &Path, gpu: &vk::PhysicalDeviceProperties) -> Option<Vec<u8>> {
    let file = fs::read(path).ok()?;
    let payload = unseal(&file, gpu);
    if payload.is_none() {
        eprintln!("note: pipeline cache {} is damaged or from another driver; rebuilding it", path.display());
    }
    payload.map(<[u8]>::to_vec)
}

/// Writes a temporary file and renames it, so readers see the old or the new file, never half of one.
fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let write = || {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_file_is_accepted_only_intact_and_from_the_same_gpu() {
        let gpu = vk::PhysicalDeviceProperties {
            vendor_id: 0x8086,
            device_id: 0x9A49,
            pipeline_cache_uuid: [7; 16],
            ..Default::default()
        };
        let mut payload = Vec::new();
        for w in [32u32, 1, 0x8086, 0x9A49] {
            payload.extend(w.to_le_bytes());
        }
        payload.extend([7u8; 16]);
        payload.extend([1, 2, 3]);
        let good = seal(&payload);
        assert_eq!(unseal(&good, &gpu), Some(payload.as_slice()));

        assert!(unseal(&good, &vk::PhysicalDeviceProperties { vendor_id: 0x10DE, ..gpu }).is_none());
        assert!(unseal(&good, &vk::PhysicalDeviceProperties { device_id: 1, ..gpu }).is_none());
        assert!(unseal(&good, &vk::PhysicalDeviceProperties { pipeline_cache_uuid: [9; 16], ..gpu }).is_none());
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0x10;
            assert!(unseal(&bad, &gpu).is_none(), "flip at byte {i} accepted");
            assert!(unseal(&good[..i], &gpu).is_none(), "truncation to {i} accepted");
        }
        // Valid checksum over a too-short payload.
        assert!(unseal(&seal(&payload[..20]), &gpu).is_none());
    }

    #[test]
    fn pipelines_cannot_be_created_after_loading_and_a_bad_cache_file_is_replaced() {
        let path = std::env::temp_dir().join(format!("angine_late_{}.bin", std::process::id()));
        fs::write(&path, b"garbage").unwrap();
        let config = crate::render::RenderConfig { pipeline_cache: Some(path.clone()), ..Default::default() };
        let mut r = crate::render::Renderer::headless((64, 64), &config).unwrap();
        assert!(unseal(&fs::read(&path).unwrap(), &r.ctx.phys_props).is_some(), "file was not rewritten");
        fs::remove_file(&path).unwrap();

        let desc = PipelineDesc {
            name: "late",
            vert: spv!("post.vert"),
            frag: spv!("post.frag"),
            layout: r.pipelines.post_layout,
            bindings: &[],
            attributes: &[],
            cull: vk::CullModeFlags::NONE,
            color: vk::Format::R8G8B8A8_UNORM,
            depth: None,
        };
        assert_eq!(r.pipelines.create(&r.ctx.device, &desc).unwrap_err().info.code, "E0405");
        assert_eq!(r.late_pipelines(), 1);
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temporary() {
        let dir = std::env::temp_dir().join(format!("angine_cache_{}", std::process::id()));
        let path = dir.join("p.bin");
        write_atomic(&path, b"first").unwrap();
        write_atomic(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
