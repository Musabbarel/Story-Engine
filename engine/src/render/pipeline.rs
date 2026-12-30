//! The fixed list of graphics pipelines, all built at load, and the pipeline cache file.

use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;

use ash::{Device, vk};

use crate::core::error::{self, EngineError, VkCtx};
use crate::render::RenderConfig;
use crate::render::context::VkContext;
use crate::render::material::{ALPHA_DEPTH_FEATURES, F_ALPHA_TEST, F_BLEND, F_MIRROR, FORWARD_VARIANTS};
use crate::render::overlay::UI_ATTRIBUTES;
use crate::render::resource::Vertex;

macro_rules! spv {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".spv"))
    };
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PostPush {
    pub exposure: f32,
    pub color_steps: f32,
    pub dither: f32,
    pub bloom_threshold: f32,
    pub bloom_intensity: f32,
}

/// Options of the tone pass; their sum is the position in `Pipelines::tone`.
pub(crate) const TONE_BLOOM: usize = 1;
pub(crate) const TONE_TABLE: usize = 2;

/// How a pipeline writes color.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Color {
    /// Depth only.
    None,
    Replace(vk::Format),
    /// The target is bound but not written.
    Keep(vk::Format),
    /// Multiplies the target by 1 - alpha.
    Darken(vk::Format),
    /// Source over, straight alpha.
    Over(vk::Format),
    /// Source over, premultiplied alpha.
    Add(vk::Format),
}

/// What the vertex buffer holds.
#[derive(Clone, Copy)]
pub(crate) enum Vertices<'a> {
    /// The shader makes its own.
    None,
    /// `Vertex`; the locations that the shader reads.
    Mesh(&'a [u32]),
    /// `ui::Vertex`
    Ui,
}

pub(crate) struct PipelineDesc<'a> {
    pub name: &'a str,
    pub vert: &'a [u8],
    pub frag: Option<&'a [u8]>,
    pub layout: vk::PipelineLayout,
    pub vertices: Vertices<'a>,
    /// Specialization constants 0 and 1: material features, texture slots.
    pub constants: [u32; 2],
    pub color: Color,
    pub depth: Option<vk::Format>,
    pub depth_write: bool,
    /// Only pixels with exactly the stored depth pass.
    pub depth_equal: bool,
    /// Pushes depth away from the light, against self-shadowing.
    pub depth_bias: bool,
}

pub(crate) struct Formats {
    pub internal_color: vk::Format,
    pub internal_depth: vk::Format,
    pub shadow: vk::Format,
    /// Between tone and upscale.
    pub toned: vk::Format,
    pub output: vk::Format,
}

pub(crate) struct Pipelines {
    cache: vk::PipelineCache,
    pub scene_layout: vk::PipelineLayout,
    /// One image.
    pub post_layout: vk::PipelineLayout,
    /// Three images.
    pub tone_layout: vk::PipelineLayout,
    pub ui_layout: vk::PipelineLayout,
    /// Depth of alpha-tested surfaces, for the variants with `depth_first`.
    pub alpha_depth: vk::Pipeline,
    /// One per `FORWARD_VARIANTS`, then one per custom shader; `Material::pipeline` is the position.
    pub forward: Vec<vk::Pipeline>,
    /// All materials with an opacity.
    pub glass: vk::Pipeline,
    /// Without and with alpha test.
    pub shadow: [vk::Pipeline; 2],
    pub sky: vk::Pipeline,
    pub blob: vk::Pipeline,
    pub particles: vk::Pipeline,
    pub tone: [vk::Pipeline; 4],
    /// The first step, and the others.
    pub bloom_down: [vk::Pipeline; 2],
    pub bloom_up: vk::Pipeline,
    pub upscale: vk::Pipeline,
    pub ui: vk::Pipeline,
    /// Set once loading is done: any later `create` is refused and counted.
    locked: bool,
    pub late_attempts: u64,
}

impl Pipelines {
    pub fn load(
        ctx: &VkContext,
        scene_set: vk::DescriptorSetLayout,
        post_set: vk::DescriptorSetLayout,
        tone_set: vk::DescriptorSetLayout,
        texture_slots: u32,
        formats: &Formats,
        config: &RenderConfig,
    ) -> Result<Self, EngineError> {
        let device = &ctx.device;
        let cache_path = config.pipeline_cache.as_deref();
        let old = cache_path.and_then(|p| read_cache(p, &ctx.phys_props)).unwrap_or_default();
        let cache_ci = vk::PipelineCacheCreateInfo::default().initial_data(&old);
        // SAFETY: valid device; `old` is empty or passed the checksum and device header check.
        let cache = unsafe { device.create_pipeline_cache(&cache_ci, None) }.ctx("vkCreatePipelineCache")?;
        let layout = |set, push: &[vk::PushConstantRange]| {
            let sets = [set];
            let ci = vk::PipelineLayoutCreateInfo::default().set_layouts(&sets).push_constant_ranges(push);
            // SAFETY: valid device and set layout; push ranges are below the guaranteed 128 bytes.
            unsafe { device.create_pipeline_layout(&ci, None) }.ctx("vkCreatePipelineLayout")
        };
        let scene_layout = layout(scene_set, &[])?;
        let size = size_of::<PostPush>() as u32;
        let post_push = [vk::PushConstantRange { stage_flags: vk::ShaderStageFlags::FRAGMENT, offset: 0, size }];
        let post_layout = layout(post_set, &post_push)?;
        let tone_layout = layout(tone_set, &post_push)?;
        let ui_push = [vk::PushConstantRange { stage_flags: vk::ShaderStageFlags::VERTEX, offset: 0, size: 8 }];
        let ui_layout = layout(post_set, &ui_push)?;

        let null = vk::Pipeline::null();
        let mut this = Self {
            cache,
            scene_layout,
            post_layout,
            tone_layout,
            ui_layout,
            forward: Vec::with_capacity(FORWARD_VARIANTS.len() + config.custom_shaders.len()),
            alpha_depth: null,
            glass: null,
            shadow: [null; 2],
            sky: null,
            blob: null,
            particles: null,
            tone: [null; 4],
            bloom_down: [null; 2],
            bloom_up: null,
            upscale: null,
            ui: null,
            locked: false,
            late_attempts: 0,
        };

        // Every pipeline of the renderer is created below. Add new ones here.
        let without = if config.mirror_scale > 0.0 { !0 } else { !F_MIRROR };
        let scene = |features| PipelineDesc {
            name: "forward",
            vert: spv!("forward.vert"),
            frag: Some(spv!("forward.frag")),
            layout: scene_layout,
            vertices: Vertices::Mesh(&[0, 1, 2, 3]),
            constants: [features & !F_BLEND & without, texture_slots],
            color: Color::Replace(formats.internal_color),
            depth: Some(formats.internal_depth),
            depth_write: true,
            depth_equal: false,
            depth_bias: false,
        };
        for v in &FORWARD_VARIANTS {
            if v.features & F_MIRROR & !without != 0 {
                this.forward.push(null);
                continue;
            }
            let desc = if v.depth_first {
                // The depth draw has done the alpha test.
                PipelineDesc { depth_write: false, depth_equal: true, ..scene(v.features & !F_ALPHA_TEST) }
            } else {
                scene(v.features)
            };
            let p = this.create(device, &desc)?;
            this.forward.push(p);
        }
        this.alpha_depth = this.create(
            device,
            &PipelineDesc {
                name: "alpha depth",
                frag: Some(spv!("alpha_depth.frag")),
                color: Color::Keep(formats.internal_color),
                // The same as in the shading pipeline, or the positions could differ in the last bit.
                ..scene(ALPHA_DEPTH_FEATURES & !F_ALPHA_TEST)
            },
        )?;
        this.glass = this.create(
            device,
            &PipelineDesc {
                name: "glass",
                constants: [without, texture_slots],
                color: Color::Add(formats.internal_color),
                depth_write: false,
                ..scene(!0)
            },
        )?;
        for shader in &config.custom_shaders {
            let features = if shader.has_alpha { !0 } else { !F_ALPHA_TEST };
            let desc = PipelineDesc { name: shader.name(), frag: Some(shader.spirv()), ..scene(features) };
            let p = this.create(device, &desc)?;
            this.forward.push(p);
        }
        let shadow = |frag| PipelineDesc {
            name: "shadow",
            vert: spv!("shadow.vert"),
            frag,
            vertices: Vertices::Mesh(&[0, 2]),
            color: Color::None,
            depth: Some(formats.shadow),
            depth_bias: true,
            ..scene(!0)
        };
        this.shadow =
            [this.create(device, &shadow(None))?, this.create(device, &shadow(Some(spv!("shadow_alpha.frag"))))?];
        this.sky = this.create(
            device,
            &PipelineDesc {
                name: "sky",
                vert: spv!("sky.vert"),
                frag: Some(spv!("sky.frag")),
                vertices: Vertices::None,
                depth_write: false,
                ..scene(!0)
            },
        )?;
        this.blob = this.create(
            device,
            &PipelineDesc {
                name: "blob",
                vert: spv!("blob.vert"),
                frag: Some(spv!("blob.frag")),
                vertices: Vertices::None,
                color: Color::Darken(formats.internal_color),
                depth_write: false,
                ..scene(!0)
            },
        )?;
        this.particles = this.create(
            device,
            &PipelineDesc {
                name: "particles",
                vert: spv!("particle.vert"),
                frag: Some(spv!("particle.frag")),
                vertices: Vertices::None,
                color: Color::Add(formats.internal_color),
                depth_write: false,
                ..scene(!0)
            },
        )?;
        let fullscreen = |name, frag, target| PipelineDesc {
            name,
            vert: spv!("fullscreen.vert"),
            frag: Some(frag),
            layout: post_layout,
            vertices: Vertices::None,
            color: Color::Replace(target),
            depth: None,
            depth_write: false,
            ..scene(!0)
        };
        for options in 0..this.tone.len() {
            let desc = PipelineDesc {
                layout: tone_layout,
                constants: [options as u32, 0],
                ..fullscreen("tone", spv!("tone.frag"), formats.toned)
            };
            this.tone[options] = this.create(device, &desc)?;
        }
        for (i, first) in [1, 0].into_iter().enumerate() {
            let down = fullscreen("bloom down", spv!("bloom_down.frag"), formats.internal_color);
            this.bloom_down[i] = this.create(device, &PipelineDesc { constants: [first, 0], ..down })?;
        }
        this.bloom_up = this.create(
            device,
            &PipelineDesc {
                color: Color::Add(formats.internal_color),
                ..fullscreen("bloom up", spv!("bloom_up.frag"), formats.internal_color)
            },
        )?;
        let upscale: &[u8] = if config.anti_alias { spv!("upscale_aa.frag") } else { spv!("upscale.frag") };
        this.upscale = this.create(device, &fullscreen("upscale", upscale, formats.output))?;
        this.ui = this.create(
            device,
            &PipelineDesc {
                vert: spv!("ui.vert"),
                layout: ui_layout,
                vertices: Vertices::Ui,
                color: Color::Over(formats.output),
                ..fullscreen("ui", spv!("ui.frag"), formats.output)
            },
        )?;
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

    /// The only place that creates pipelines. Refuses once loading is done.
    pub fn create(&mut self, device: &Device, d: &PipelineDesc<'_>) -> Result<vk::Pipeline, EngineError> {
        if self.locked {
            self.late_attempts += 1;
            return Err(EngineError::new(error::PIPELINE_AFTER_LOAD, d.name, "created after load", "created at load"));
        }
        let module = |spv: &[u8]| {
            let words = ash::util::read_spv(&mut Cursor::new(spv))
                .map_err(|e| EngineError::new(error::SHADER_FILE_INVALID, d.name, e.to_string(), "SPIR-V"))?;
            // SAFETY: valid device; `words` is SPIR-V compiled by glslc.
            unsafe { device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None) }
                .ctx("vkCreateShaderModule")
        };
        let entries = [0, 1].map(|i| vk::SpecializationMapEntry { constant_id: i, offset: i * 4, size: 4 });
        let constants: Vec<u8> = d.constants.iter().flat_map(|c| c.to_le_bytes()).collect();
        let special = vk::SpecializationInfo::default().map_entries(&entries).data(&constants);
        let stage = |stage, module| {
            vk::PipelineShaderStageCreateInfo::default()
                .stage(stage)
                .module(module)
                .name(c"main")
                .specialization_info(&special)
        };
        let mut stages = vec![stage(vk::ShaderStageFlags::VERTEX, module(d.vert)?)];
        if let Some(frag) = d.frag {
            stages.push(stage(vk::ShaderStageFlags::FRAGMENT, module(frag)?));
        }
        let attribute =
            |location, format, offset| vk::VertexInputAttributeDescription { location, binding: 0, format, offset };
        let mesh = [
            attribute(0, vk::Format::R32G32B32_SFLOAT, 0),
            attribute(1, vk::Format::R8G8B8A8_SNORM, 12),
            attribute(2, vk::Format::R16G16_SFLOAT, 16),
            attribute(3, vk::Format::R16G16_UNORM, 20),
        ];
        let (stride, attributes): (_, Vec<_>) = match d.vertices {
            Vertices::None => (0, Vec::new()),
            Vertices::Mesh(used) => {
                (size_of::<Vertex>(), mesh.into_iter().filter(|a| used.contains(&a.location)).collect())
            }
            Vertices::Ui => {
                let all = UI_ATTRIBUTES.iter().enumerate();
                (size_of::<crate::ui::Vertex>(), all.map(|(i, &(f, at))| attribute(i as u32, f, at as u32)).collect())
            }
        };
        let bindings = [vk::VertexInputBindingDescription {
            binding: 0,
            stride: stride as u32,
            input_rate: vk::VertexInputRate::VERTEX,
        }];
        let mut vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        if !attributes.is_empty() {
            vertex_input =
                vertex_input.vertex_binding_descriptions(&bindings).vertex_attribute_descriptions(&attributes);
        }
        let assembly =
            vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .line_width(1.0)
            .depth_bias_enable(d.depth_bias)
            .depth_bias_constant_factor(4.0)
            .depth_bias_slope_factor(2.0);
        let samples =
            vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let depth = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(d.depth.is_some())
            .depth_write_enable(d.depth_write)
            .depth_compare_op(if d.depth_equal { vk::CompareOp::EQUAL } else { vk::CompareOp::LESS_OR_EQUAL });
        let (formats, blend_att) = match d.color {
            Color::None => (vec![], vec![]),
            Color::Replace(f) | Color::Darken(f) | Color::Keep(f) | Color::Over(f) | Color::Add(f) => {
                let mask = match d.color {
                    Color::Keep(_) => vk::ColorComponentFlags::empty(),
                    _ => vk::ColorComponentFlags::RGBA,
                };
                let (one, rest) = (vk::BlendFactor::ONE, vk::BlendFactor::ONE_MINUS_SRC_ALPHA);
                let (source, dest) = match d.color {
                    Color::Darken(_) => (vk::BlendFactor::ZERO, rest),
                    Color::Over(_) => (vk::BlendFactor::SRC_ALPHA, rest),
                    Color::Add(_) => (one, rest),
                    _ => (one, vk::BlendFactor::ZERO),
                };
                let blend = vk::PipelineColorBlendAttachmentState::default()
                    .color_write_mask(mask)
                    .blend_enable(dest == rest)
                    .src_color_blend_factor(source)
                    .dst_color_blend_factor(dest)
                    .src_alpha_blend_factor(one)
                    .dst_alpha_blend_factor(rest);
                (vec![f], vec![blend])
            }
        };
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
        let mut dynamic_states = vec![vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        if matches!(d.vertices, Vertices::Mesh(_)) {
            // Per batch: double-sided materials and mirrored objects need no pipelines of their own.
            dynamic_states.extend([vk::DynamicState::CULL_MODE, vk::DynamicState::FRONT_FACE]);
        }
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let mut rendering = vk::PipelineRenderingCreateInfo::default()
            .color_attachment_formats(&formats)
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
            for s in &stages {
                device.destroy_shader_module(s.module, None);
            }
            r
        };
        built.map(|p| p[0]).map_err(|(_, r)| EngineError::vulkan(&format!("vkCreateGraphicsPipelines {}", d.name), r))
    }

    /// The device must be idle.
    pub fn destroy(&mut self, device: &Device) {
        // SAFETY: device is idle and these handles are not used again.
        unsafe {
            let many = self.forward.iter().chain(&self.shadow).chain(&self.tone).chain(&self.bloom_down);
            for &p in many.chain([
                &self.alpha_depth,
                &self.glass,
                &self.sky,
                &self.blob,
                &self.particles,
                &self.bloom_up,
                &self.upscale,
                &self.ui,
            ]) {
                device.destroy_pipeline(p, None);
            }
            device.destroy_pipeline_layout(self.post_layout, None);
            device.destroy_pipeline_layout(self.ui_layout, None);
            device.destroy_pipeline_layout(self.tone_layout, None);
            device.destroy_pipeline_layout(self.scene_layout, None);
            device.destroy_pipeline_cache(self.cache, None);
        }
    }
}

// ------------------------------------------------------------- cache file
//
// File = magic, FNV-1a 64 of the payload, payload. Drivers check the payload header themselves, but
// not every driver survives a damaged body, hence the checksum.

const MAGIC: &[u8; 8] = b"ANGPC001";

pub(crate) fn fnv1a64(bytes: &[u8]) -> u64 {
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
        let path = std::env::temp_dir().join(format!("story_engine_late_{}.bin", std::process::id()));
        fs::write(&path, b"garbage").unwrap();
        let config = crate::render::RenderConfig { pipeline_cache: Some(path.clone()), ..Default::default() };
        let mut r = crate::render::Renderer::headless((64, 64), &config).unwrap();
        assert!(unseal(&fs::read(&path).unwrap(), &r.ctx.phys_props).is_some(), "file was not rewritten");
        fs::remove_file(&path).unwrap();

        let desc = PipelineDesc {
            name: "late",
            vert: spv!("fullscreen.vert"),
            frag: Some(spv!("upscale.frag")),
            layout: r.pipelines.post_layout,
            vertices: Vertices::None,
            constants: [0; 2],
            color: Color::Replace(vk::Format::R8G8B8A8_UNORM),
            depth: None,
            depth_write: false,
            depth_equal: false,
            depth_bias: false,
        };
        assert_eq!(r.pipelines.create(&r.ctx.device, &desc).unwrap_err().info.code, "E0405");
        assert_eq!(r.late_pipelines(), 1);
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temporary() {
        let dir = std::env::temp_dir().join(format!("story_engine_cache_{}", std::process::id()));
        let path = dir.join("p.bin");
        write_atomic(&path, b"first").unwrap();
        write_atomic(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
