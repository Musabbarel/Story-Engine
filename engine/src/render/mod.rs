//! Vulkan 1.3 renderer. Draws the 3D scene at a low internal resolution, then tone, dither and color
//! reduction at that size, then a nearest upscale into a window or an offscreen image. `RenderConfig::native`
//! draws at the size of the output instead and leaves the upscale out.
//!
//! Guide with examples: `docs/ai/render.md`.

mod alloc;
mod baked;
mod bindings;
mod context;
mod custom;
mod grade;
mod level;
mod light;
mod lod;
mod material;
mod mirror;
pub mod models;
pub mod night;
mod overlay;
mod pass;
mod pipeline;
mod resource;
pub mod scene;
mod smoke;
mod submit;
mod swapchain;

use std::path::{Path, PathBuf};

use ash::vk;
use glam::Vec3;
use serde::Serialize;
use winit::window::Window;

use crate::core::error::{self, EngineError, VkCtx};
use crate::core::measure::{Scope, Scopes};
use crate::particles::{self, Batches};
use crate::ui;

pub use baked::LevelLight;
pub use context::validation_messages;
pub use custom::{CustomShader, MAX_CUSTOM_SHADERS, MAX_TEXTURE_READS};
pub use level::Level;
pub use light::{
    Environment, Fog, LIGHTS_PER_OBJECT, Light, MAX_LIGHTMAP_LAYERS, MAX_LIGHTMAP_PAGES, MAX_LIGHTS, Moon, Probe,
    ProbeGrid, Shadow, Sky, Spot, Sun, light_direction, rgb9e5,
};
pub use lod::coarse_indices;
pub use material::{
    Custom, CustomShaderId, Flow, Material, MaterialDesc, Mirror, NormalMap, Reflective, Texture, Wind,
};
pub use mirror::MirrorSettings;
pub use pass::{UpscaleRect, upscale_rect};
pub use resource::{
    BlockFormat, ColorTable, ColorTableHandle, Cubemap, CubemapHandle, Lightmap, LightmapDesc, LightmapHandle,
    MaterialHandle, Mesh, MeshDesc, MeshHandle, SkinVertex, SkyTexture, SkyTextureHandle, TextureArray,
    TextureArrayDesc, TextureArrayHandle, TextureData, Vertex,
};
pub use submit::{Baked, BlobShadow, Camera, DrawItem, DrawList, FrameStats, InMirrors, MAX_POSES, PoseId};

use alloc::{GpuAllocator, GpuBuffer, GpuImage, ImageDesc, MemoryKind, Staging};
use bindings::{SceneBindings, SlotBuffers};
use context::VkContext;
use grade::Grade;
use level::Levels;
use light::{FrameUniform, shadow_view};
use material::FORWARD_VARIANTS;
use overlay::UiPass;
use pass::{FrameRecord, InternalTargets, queries_per_frame, shadow_map};
use pipeline::{Formats, Pipelines};
use resource::ResourceStore;
use smoke::{GpuParticle, ParticleProbes};
use submit::{Batcher, Lod, Views};
use swapchain::WindowSwapchain;

const FRAMES_IN_FLIGHT: usize = 2;
const PARTICLE_BYTES: usize = particles::CAPACITY * size_of::<GpuParticle>();
// Keeps the second slot aligned.
const _: () = assert!(PARTICLE_BYTES.is_multiple_of(256));
const HEADLESS_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// The frame was submitted (and queued for display when there is a window).
    Presented,
    /// Nothing was drawn: swapchain was stale or the size was zero.
    Skipped,
}

/// Optional parts of a frame.
#[derive(Clone, Copy, Default)]
pub struct Layers<'a> {
    /// Drawn at output resolution over everything. Needs `Renderer::set_ui_textures` once.
    pub ui: Option<&'a ui::Ui<'a>>,
    pub particles: Option<ParticleLayer<'a>>,
}

/// Particles in the 3D scene. Alpha ones take the light of their surroundings: `Renderer::set_particle_probes` or
/// the ambient colors, the sun and the lamps, without shadows. Additive ones glow by themselves.
#[derive(Clone, Copy)]
pub struct ParticleLayer<'a> {
    pub batches: &'a Batches<'a>,
    /// `particles::Instance::layer` picks the layer.
    pub sprites: TextureArrayHandle,
}

/// GPU time of one finished frame.
#[derive(Clone, Copy, Debug)]
pub struct GpuTimes {
    pub total_ms: f64,
    pub shadow_ms: f64,
    /// The picture in the mirrors.
    pub mirror_ms: f64,
    /// The whole 3D pass. Contains `custom_ms` and `sky_ms`.
    pub forward_ms: f64,
    /// Per custom shader, in the order of `RenderConfig::custom_shaders`.
    pub custom_ms: [f64; MAX_CUSTOM_SHADERS],
    /// Sky, blob shadows and particles.
    pub sky_ms: f64,
    pub post_ms: f64,
    pub ui_ms: f64,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct GpuMemory {
    /// Taken from the driver.
    pub reserved_bytes: u64,
    /// In use inside `reserved_bytes`.
    pub used_bytes: u64,
}

/// Look of the final pass. Can change every frame.
#[derive(Clone, Copy, Debug)]
pub struct PostSettings {
    pub exposure: f32,
    /// Levels per color channel, at least 2. 32 is the 15-bit color of the PS1.
    pub color_levels: u32,
    /// 0 = banding, 1 = full ordered dither.
    pub dither: f32,
    /// Glow around bright spots. `None` costs nothing.
    pub bloom: Option<Bloom>,
    /// Color grading, from `Renderer::create_color_table`. `None` costs nothing.
    pub color_table: Option<ColorTableHandle>,
}

#[derive(Clone, Copy, Debug)]
pub struct Bloom {
    /// Brightness after `exposure` from which on a surface glows. White paper in good light is about 1.
    pub threshold: f32,
    pub intensity: f32,
}

impl Default for Bloom {
    fn default() -> Self {
        Self { threshold: 1.0, intensity: 0.35 }
    }
}

impl Default for PostSettings {
    fn default() -> Self {
        Self { exposure: 1.0, color_levels: 32, dither: 1.0, bloom: None, color_table: None }
    }
}

/// Fixed at startup. The limits are allocated up front.
#[derive(Clone, Debug)]
pub struct RenderConfig {
    /// 3D resolution, each side at least 1. Scaled up to the output.
    pub internal_size: (u32, u32),
    /// Draws the 3D scene at the size of the output and follows it when the window changes; `internal_size` is
    /// not used then. `PostSettings::color_levels` starts at 256 instead of 32.
    pub native: bool,
    /// Side of the picture in mirrors (`MaterialDesc::mirror`) relative to the 3D image, at most 1. 0.5 is a good
    /// start. 0 = no mirrors: they take no memory and no time then, and such a material is refused.
    pub mirror_scale: f32,
    /// Smooths jagged edges (FXAA). For `native` and other large sizes.
    pub anti_alias: bool,
    /// Blends between texels and mips of material textures instead of showing square texels.
    pub smooth_textures: bool,
    /// `None` turns the pipeline cache file off.
    pub pipeline_cache: Option<PathBuf>,
    pub max_meshes: usize,
    /// At most 65535, and what the GPU allows.
    pub max_texture_arrays: usize,
    pub max_materials: usize,
    /// All meshes together.
    pub max_vertices: u32,
    /// All meshes together.
    pub max_indices: u32,
    /// All skinned meshes together.
    pub max_skin_vertices: u32,
    /// Visible draw items per frame.
    pub max_instances: usize,
    /// Each for lightmaps, cubemaps and sky textures.
    pub max_lightmaps: usize,
    /// Pixels per side of the shadow map.
    pub shadow_size: u32,
    /// Of a level that is loading, per frame.
    pub upload_bytes_per_frame: usize,
    /// Quads of a `ui::Ui` per frame.
    pub max_ui_quads: usize,
    /// At most `MAX_CUSTOM_SHADERS`, with different names.
    pub custom_shaders: Vec<CustomShader>,
}

impl Default for RenderConfig {
    fn default() -> Self {
        let cache_dir = if cfg!(windows) {
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute())
        } else {
            std::env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        };
        Self {
            internal_size: (427, 240),
            native: false,
            mirror_scale: 0.0,
            anti_alias: false,
            smooth_textures: false,
            pipeline_cache: cache_dir.map(|d| d.join("story-engine").join("pipelines.bin")),
            max_meshes: 4096,
            max_texture_arrays: 64,
            max_materials: 2048,
            max_vertices: 524_288,
            max_indices: 1_572_864,
            max_skin_vertices: 65_536,
            max_instances: 8192,
            max_lightmaps: 8,
            shadow_size: 512,
            upload_bytes_per_frame: 1 << 20,
            max_ui_quads: 4096,
            custom_shaders: Vec::new(),
        }
    }
}

struct FrameSlot {
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    acquire: vk::Semaphore,
    /// Timestamps were written and not read yet.
    queried: bool,
}

enum Output {
    Window(WindowSwapchain),
    Headless(GpuImage),
}

impl Output {
    fn size(&self) -> (u32, u32) {
        let e = match self {
            Self::Window(sc) => sc.extent,
            Self::Headless(image) => image.extent,
        };
        (e.width.max(1), e.height.max(1))
    }
}

pub struct Renderer {
    /// Look of the final pass.
    pub post: PostSettings,
    /// Objects with a smaller diameter on screen, in internal pixels, use the coarse detail level of their mesh.
    /// 0 = never.
    pub lod_pixels: f32,
    /// What the picture in mirrors contains.
    pub mirror: MirrorSettings,
    /// Plane of the mirror picture of the last frame.
    mirror_plane: Option<glam::Vec4>,
    native: bool,
    stats: FrameStats,
    gpu_times: Option<GpuTimes>,
    /// At least one frame was submitted.
    drawn: bool,
    slot: usize,
    frames: [FrameSlot; FRAMES_IN_FLIGHT],
    /// Null when the queue has no timestamps.
    queries: vk::QueryPool,
    batcher: Batcher,
    pipelines: Pipelines,
    internal: InternalTargets,
    shadow_map: GpuImage,
    bindings: SceneBindings,
    /// One `FrameUniform` per slot, always mapped.
    frame_buf: GpuBuffer,
    frame_stride: u64,
    /// `particles::CAPACITY` instances per slot, always mapped.
    particle_buf: GpuBuffer,
    particle_probes: Option<ParticleProbes>,
    /// Reused, so that sorting does not allocate.
    particle_keys: Vec<(u32, u32)>,
    custom_names: Vec<String>,
    resources: ResourceStore,
    grade: Grade,
    ui: UiPass,
    staging: Staging,
    levels: Levels,
    /// Number of the next frame.
    frame: u64,
    output: Output,
    allocator: GpuAllocator,
    /// Dropped after `Drop::drop` has destroyed everything made from it.
    ctx: VkContext,
}

impl Renderer {
    /// Renders into `window`, which must outlive the renderer.
    pub fn new(window: &Window, config: &RenderConfig) -> Result<Self, EngineError> {
        let size = window.inner_size();
        Self::init(VkContext::new_windowed(window)?, (size.width, size.height), config)
    }

    /// Renders into an offscreen image of `size` (each side at least 1). Needs no display server.
    pub fn headless(size: (u32, u32), config: &RenderConfig) -> Result<Self, EngineError> {
        Self::init(VkContext::new_headless()?, size, config)
    }

    fn init(ctx: VkContext, size: (u32, u32), config: &RenderConfig) -> Result<Self, EngineError> {
        // A failed start ends the program. Leaking the context then is safe; destroying the device
        // while half of its objects are alive is not.
        let ctx = std::mem::ManuallyDrop::new(ctx);
        let mut allocator = GpuAllocator::new(ctx.mem_props);
        let output = if ctx.surface.is_some() {
            Output::Window(WindowSwapchain::new(&ctx, size)?)
        } else {
            Output::Headless(headless_image(&ctx, &mut allocator, size)?)
        };
        let names: Vec<String> = config.custom_shaders.iter().map(|s| s.name().to_owned()).collect();
        let unique = names.iter().enumerate().all(|(i, n)| !names[..i].contains(n));
        if names.len() > MAX_CUSTOM_SHADERS || !unique {
            let limit = format!("at most {MAX_CUSTOM_SHADERS} different names");
            return Err(EngineError::new(error::SHADER_LIST_INVALID, "custom_shaders", names.join(", "), limit));
        }
        let limits = &ctx.phys_props.limits;
        // White pixel and the five single images come on top of the arrays.
        let max_arrays = limits.max_per_stage_descriptor_samplers.min(65_541) as usize - 6;
        if config.max_texture_arrays > max_arrays {
            let (asked, limit) = (config.max_texture_arrays.to_string(), format!("{max_arrays} on this GPU"));
            return Err(EngineError::new(error::RESOURCE_POOL_FULL, "max_texture_arrays", asked, limit));
        }
        let mut staging = Staging::new(&ctx.device, &mut allocator)?;
        let resources = ResourceStore::new(&ctx, &mut allocator, &mut staging, config)?;
        let mirrors = config.mirror_scale > 0.0;
        let internal_size = if config.native { output.size() } else { config.internal_size };
        let direct = config.native && !config.anti_alias;
        let internal = InternalTargets::new(&ctx, &mut allocator, internal_size, direct, config.mirror_scale)?;
        let shadow_map = shadow_map(&ctx, &mut allocator, config.shadow_size)?;
        let batcher = Batcher::new(&ctx.device, &mut allocator, config.max_instances, mirrors)?;
        // 256 is the largest uniform buffer offset alignment Vulkan allows a driver to ask for.
        let frame_stride = (size_of::<FrameUniform>() as u64).next_multiple_of(256);
        let frame_buf = allocator.create_buffer(
            &ctx.device,
            frame_stride * (FRAMES_IN_FLIGHT * if mirrors { 2 } else { 1 }) as u64,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
            MemoryKind::Upload,
            "frame uniforms",
        )?;
        let particle_buf = allocator.create_buffer(
            &ctx.device,
            (PARTICLE_BYTES * FRAMES_IN_FLIGHT) as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            MemoryKind::Upload,
            "particles",
        )?;
        let slot_buffers = SlotBuffers {
            frame: &frame_buf,
            frame_stride,
            instances: &batcher.ring,
            instances_stride: batcher.stride,
            bones: &batcher.bones,
            particles: &particle_buf,
        };
        let shadow_view = (shadow_map.view, shadow_map.format);
        let bindings = SceneBindings::new(
            &ctx,
            &resources,
            &slot_buffers,
            shadow_view.0,
            shadow_view.1,
            config.smooth_textures,
            mirrors,
        )?;
        set_targets(&ctx, &bindings, &internal, &resources);
        let levels =
            Levels::new(&ctx.device, &mut allocator, config.upload_bytes_per_frame, config.max_texture_arrays)?;
        let grade = Grade::new(&ctx, &mut allocator, internal.set_layout, &internal.color, &resources.black_table)?;
        let ui = UiPass::new(&ctx, &mut allocator, &mut staging, internal.set_layout, config.max_ui_quads)?;
        let output_format = match &output {
            Output::Window(sc) => sc.format.format,
            Output::Headless(image) => image.format,
        };
        let formats = Formats {
            internal_color: internal.color.format,
            internal_depth: internal.depth.format,
            shadow: shadow_map.format,
            toned: internal.toned.as_ref().map_or(output_format, |i| i.format),
            output: output_format,
        };
        let texture_slots = resources.texture_views.len() as u32;
        let pipelines = Pipelines::load(
            &ctx,
            bindings.layout,
            internal.set_layout,
            grade.tone_layout,
            texture_slots,
            &formats,
            config,
        )?;

        let frames = [frame_slot(&ctx)?, frame_slot(&ctx)?];
        let queries = if ctx.ts_mask == 0 {
            vk::QueryPool::null()
        } else {
            let ci = vk::QueryPoolCreateInfo::default()
                .query_type(vk::QueryType::TIMESTAMP)
                .query_count(queries_per_frame(names.len()) * FRAMES_IN_FLIGHT as u32);
            // SAFETY: valid device.
            unsafe { ctx.device.create_query_pool(&ci, None) }.ctx("vkCreateQueryPool")?
        };
        Ok(Self {
            // 32 levels are a style of large pixels; in small ones their dither is only noise.
            post: PostSettings { color_levels: if config.native { 256 } else { 32 }, ..PostSettings::default() },
            lod_pixels: 50.0,
            mirror: MirrorSettings::default(),
            mirror_plane: None,
            native: config.native,
            stats: FrameStats::default(),
            gpu_times: None,
            drawn: false,
            slot: 0,
            frames,
            queries,
            batcher,
            pipelines,
            internal,
            shadow_map,
            bindings,
            frame_buf,
            frame_stride,
            particle_buf,
            particle_probes: None,
            particle_keys: Vec::with_capacity(particles::CAPACITY),
            custom_names: names,
            resources,
            grade,
            ui,
            staging,
            levels,
            frame: 0,
            output,
            allocator,
            ctx: std::mem::ManuallyDrop::into_inner(ctx),
        })
    }

    // ------------------------------------------------------------- resources
    //
    // Loading-time calls: they allocate and wait for the GPU. A stale handle is never an error when
    // destroying (`false`) or drawing (counted in `FrameStats::rejected`).

    /// Triangle list, counter-clockwise front faces.
    pub fn create_mesh(&mut self, vertices: &[Vertex], indices: &[u32]) -> Result<MeshHandle, EngineError> {
        self.create_mesh_with(&MeshDesc { vertices, indices, ..MeshDesc::default() })
    }

    /// `create_mesh` with a coarse detail level and a skin.
    pub fn create_mesh_with(&mut self, desc: &MeshDesc<'_>) -> Result<MeshHandle, EngineError> {
        self.resources.create_mesh(&self.ctx, &mut self.staging, desc)
    }

    pub fn destroy_mesh(&mut self, mesh: MeshHandle) -> Result<bool, EngineError> {
        self.resources.destroy_mesh(&self.ctx, mesh)
    }

    pub fn create_texture_array(&mut self, desc: &TextureArrayDesc<'_>) -> Result<TextureArrayHandle, EngineError> {
        self.resources.create_texture_array(&self.ctx, &mut self.allocator, &mut self.staging, desc)
    }

    pub fn destroy_texture_array(&mut self, texture: TextureArrayHandle) -> Result<bool, EngineError> {
        self.resources.destroy_texture_array(&self.ctx, &mut self.allocator, texture)
    }

    pub fn create_material(&mut self, desc: &MaterialDesc) -> Result<MaterialHandle, EngineError> {
        self.resources.create_material(desc)
    }

    /// Makes a material a mirror, or no longer. For materials of a loaded level, which come without mirrors. `false`
    /// for a stale handle. Waits for the GPU.
    pub fn set_mirror(&mut self, material: MaterialHandle, mirror: Option<Mirror>) -> Result<bool, EngineError> {
        self.resources.set_mirror(&self.ctx, material, mirror)
    }

    pub fn destroy_material(&mut self, material: MaterialHandle) -> Result<bool, EngineError> {
        self.resources.destroy_material(&self.ctx, material)
    }

    pub fn create_lightmap(&mut self, desc: &LightmapDesc<'_>) -> Result<LightmapHandle, EngineError> {
        self.resources.create_lightmap(&self.ctx, &mut self.allocator, &mut self.staging, desc)
    }

    pub fn destroy_lightmap(&mut self, lightmap: LightmapHandle) -> Result<bool, EngineError> {
        self.resources.destroy_lightmap(&self.ctx, &mut self.allocator, lightmap)
    }

    /// Six square faces of `rgb9e5` texels in the order +x, -x, +y, -y, +z, -z (Vulkan cube layout).
    pub fn create_cubemap(&mut self, size: u32, faces: &[u32]) -> Result<CubemapHandle, EngineError> {
        self.resources.create_cubemap(&self.ctx, &mut self.allocator, &mut self.staging, size, faces)
    }

    pub fn destroy_cubemap(&mut self, cubemap: CubemapHandle) -> Result<bool, EngineError> {
        self.resources.destroy_cubemap(&self.ctx, &mut self.allocator, cubemap)
    }

    /// `rgb9e5` texels of the upper half and lower half of the sky as one 2:1 panorama: top row = straight
    /// up, middle row = horizon, middle column = -z. The lower half is never seen.
    pub fn create_sky_texture(&mut self, size: (u32, u32), texels: &[u32]) -> Result<SkyTextureHandle, EngineError> {
        self.resources.create_sky_texture(&self.ctx, &mut self.allocator, &mut self.staging, size, texels)
    }

    pub fn destroy_sky_texture(&mut self, sky: SkyTextureHandle) -> Result<bool, EngineError> {
        self.resources.destroy_sky_texture(&self.ctx, &mut self.allocator, sky)
    }

    /// Color grading for `PostSettings::color_table`. `grade` maps a color as it would be on screen, sRGB encoded
    /// 0..1, to the one wanted instead. It is sampled at 32 steps per channel, blended in between.
    pub fn create_color_table(&mut self, grade: impl Fn(Vec3) -> Vec3) -> Result<ColorTableHandle, EngineError> {
        self.resources.create_color_table(&self.ctx, &mut self.allocator, &mut self.staging, grade)
    }

    pub fn destroy_color_table(&mut self, table: ColorTableHandle) -> Result<bool, EngineError> {
        self.resources.destroy_color_table(&self.ctx, &mut self.allocator, table)
    }

    /// Baked light for alpha particles; without it they take the ambient colors. The grid is copied, so call again
    /// when a switch changes it (`LevelLight::probes`). Allocates.
    pub fn set_particle_probes(&mut self, grid: Option<ProbeGrid<'_>>) {
        self.particle_probes = grid.map(|g| ParticleProbes::new(&g));
    }

    /// Font atlas and images of the UI; replaces the ones before. Image 0 of the slice is texture 1 of `Ui`.
    /// Call again when the font was loaded for another height.
    pub fn set_ui_textures(&mut self, font: &ui::Font<'_>, images: &[ui::Image<'_>]) -> Result<(), EngineError> {
        self.ui.set_textures(&self.ctx, &mut self.allocator, &mut self.staging, font, images)
    }

    /// Starts loading a package (docs/ai/assets.md) in the background. Go on drawing: each frame uploads a part of
    /// it. The result comes from `take_level`, in the order of the calls. E0404 when 8 files wait already.
    pub fn load_level(&mut self, path: impl Into<PathBuf>) -> Result<(), EngineError> {
        self.levels.request(path.into())
    }

    /// The next level that is complete, or why its file could not be used. `None` = nothing new.
    pub fn take_level(&mut self) -> Option<Result<Level, EngineError>> {
        self.levels.take()
    }

    /// Frees a level once the frames in flight are done, without waiting for them. Do not draw its items any more.
    pub fn unload_level(&mut self, level: Level) {
        self.levels.retire(&mut self.resources, self.frame, level);
    }

    /// Finds a shader of `RenderConfig::custom_shaders` by name (its file name without extension).
    pub fn custom_shader(&self, name: &str) -> Option<CustomShaderId> {
        self.custom_names.iter().position(|n| n == name).map(|i| CustomShaderId(i as u8))
    }

    /// Names of the custom shaders, in the order of `GpuTimes::custom_ms`.
    pub fn custom_shader_names(&self) -> &[String] {
        &self.custom_names
    }

    // ----------------------------------------------------------------- info

    pub fn device_name(&self) -> &str {
        &self.ctx.device_name
    }

    /// `"enabled"`, `"not_installed"` (dev build, layer missing) or `"off_release"`.
    pub fn validation(&self) -> &'static str {
        self.ctx.validation
    }

    pub fn output_size(&self) -> (u32, u32) {
        self.output.size()
    }

    /// Size of the 3D image. With `RenderConfig::native` that of the output as of the last frame.
    pub fn internal_size(&self) -> (u32, u32) {
        let e = self.internal.color.extent;
        (e.width, e.height)
    }

    /// Width / height of the internal image, for `Camera::perspective`. With `RenderConfig::native`, `draw` corrects
    /// a camera that was made before the output changed its shape.
    pub fn aspect(&self) -> f32 {
        let (w, h) = self.internal_size();
        w as f32 / h as f32
    }

    pub fn present_mode(&self) -> String {
        match &self.output {
            Output::Window(sc) => format!("{:?}", sc.present_mode),
            Output::Headless(_) => "none (headless)".into(),
        }
    }

    pub fn gpu_memory(&self) -> GpuMemory {
        GpuMemory { reserved_bytes: self.allocator.slab_bytes(), used_bytes: self.allocator.used_bytes() }
    }

    /// Pipelines requested after loading. Each was refused with E0405; must stay 0.
    pub fn late_pipelines(&self) -> u64 {
        self.pipelines.late_attempts
    }

    /// Counts of the last drawn frame.
    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    /// GPU time of the newest finished frame not returned before. Lags `draw` by two frames.
    pub fn take_gpu_times(&mut self) -> Option<GpuTimes> {
        self.gpu_times.take()
    }

    // -------------------------------------------------------------- drawing

    /// Call when the window reports a resize.
    pub fn mark_resized(&mut self) {
        if let Output::Window(sc) = &mut self.output {
            sc.needs_recreate = true;
        }
    }

    /// Draws one frame. `size` is the current output size in pixels; a zero side skips the frame.
    /// Allocates nothing unless the size changed.
    pub fn draw(
        &mut self,
        size: (u32, u32),
        camera: &Camera,
        env: &Environment,
        draws: &DrawList,
        scopes: &mut Scopes,
    ) -> Result<Outcome, EngineError> {
        self.draw_layers(size, camera, env, draws, &Layers::default(), scopes)
    }

    /// `draw`, with what lies over the 3D scene.
    pub fn draw_layers(
        &mut self,
        size: (u32, u32),
        camera: &Camera,
        env: &Environment,
        draws: &DrawList,
        layers: &Layers<'_>,
        scopes: &mut Scopes,
    ) -> Result<Outcome, EngineError> {
        if size.0 == 0 || size.1 == 0 {
            return Ok(Outcome::Skipped);
        }
        // Before anything of this frame is acquired, so that an error leaves no trace.
        layers.ui.map_or(Ok(()), |ui| self.ui.check(ui))?;
        let sprites = match &layers.particles {
            Some(p) => self.resources.texture_slot(p.sprites).ok_or_else(|| {
                EngineError::new(error::INVALID_MATERIAL, "particle sprites", "stale TextureArrayHandle", "a live one")
            })?,
            None => 0,
        };
        match &mut self.output {
            Output::Window(sc) => {
                if sc.needs_recreate {
                    if !sc.recreate(&self.ctx, size)? {
                        return Ok(Outcome::Skipped);
                    }
                    sc.needs_recreate = false;
                }
            }
            Output::Headless(image) => {
                if (image.extent.width, image.extent.height) != size {
                    let new = headless_image(&self.ctx, &mut self.allocator, size)?;
                    self.ctx.wait_idle()?;
                    self.allocator.destroy_image(&self.ctx.device, &std::mem::replace(image, new));
                }
            }
        }

        let fitted;
        let camera = if self.native {
            let output = self.output.size();
            if self.internal_size() != output {
                self.resize_targets(output)?;
            }
            fitted = camera.with_aspect(self.aspect());
            &fitted
        } else {
            camera
        };
        let shadow = shadow_view(env, camera, self.shadow_map.extent.width)?;

        let slot = self.slot;
        let FrameSlot { cmd, fence, acquire, .. } = self.frames[slot];
        let t = scopes.begin();
        // SAFETY: `fence` belongs to this device.
        unsafe { self.ctx.device.wait_for_fences(&[fence], true, u64::MAX) }.ctx("vkWaitForFences")?;
        scopes.end(Scope::FenceWait, t);
        self.read_gpu_times(slot)?;
        self.levels.step(&self.ctx, &mut self.allocator, &mut self.resources, self.frame, slot);

        let (output_image, output_view, output_extent, output_final, acquired) = match &mut self.output {
            Output::Window(sc) => {
                let t = scopes.begin();
                // SAFETY: the last use of `acquire` ended before `fence` was signaled.
                let next = unsafe { sc.loader.acquire_next_image(sc.raw, u64::MAX, acquire, vk::Fence::null()) };
                scopes.end(Scope::Acquire, t);
                let index = match next {
                    Ok((index, suboptimal)) => {
                        sc.needs_recreate |= suboptimal;
                        index
                    }
                    Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                        sc.needs_recreate = true;
                        return Ok(Outcome::Skipped);
                    }
                    Err(e) => return Err(EngineError::vulkan("vkAcquireNextImageKHR", e)),
                };
                let i = index as usize;
                (sc.images[i], sc.views[i], sc.extent, vk::ImageLayout::PRESENT_SRC_KHR, Some(index))
            }
            Output::Headless(image) => {
                (image.raw, image.view, image.extent, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, None)
            }
        };

        let t = scopes.begin();
        let internal_height = self.internal.color.extent.height;
        self.batcher.lod = Lod { pixels: self.lod_pixels, mirror_pixels: self.mirror.lod_pixels, internal_height };
        let target = self.internal.mirror.as_ref().map(|i| (i.extent.width, i.extent.height));
        let mirror = target.and_then(|size| {
            mirror::find(camera, draws, &self.resources, &self.mirror, self.mirror_plane, size).map(|m| (m, size))
        });
        self.mirror_plane = mirror.as_ref().map(|m| m.0.plane);
        let views = Views { camera, shadow: shadow.as_ref(), mirror: mirror.as_ref().map(|m| &m.0) };
        self.stats = self.batcher.prepare(slot, &views, env, draws, &self.resources);
        if let Some(layer) = &layers.particles {
            // SAFETY: the buffer is mapped, holds `CAPACITY` particles per slot, and the GPU is done with `slot`.
            // `GpuParticle` is plain numbers; the slab offset is aligned beyond its 4 bytes.
            let out = unsafe {
                let first = self.particle_buf.memory.mapped.cast::<GpuParticle>().add(slot * particles::CAPACITY);
                std::slice::from_raw_parts_mut(first, particles::CAPACITY)
            };
            let glass = &mut self.batcher.glass;
            self.stats.particles =
                smoke::write(layer, self.particle_probes.as_ref(), env, camera, glass, &mut self.particle_keys, out);
        }
        let textures = self.bindings.update(&self.ctx.device, slot, false, env, &self.resources);
        // Without casters the map is not drawn, so it must not be read either.
        let shadow = shadow.filter(|_| self.stats.shadow_casters > 0);
        let mut uniform =
            FrameUniform::new(env, camera, shadow.as_ref(), textures, self.internal_size(), sprites.into());
        let place =
            |i: usize| self.frame_buf.memory.mapped.wrapping_add(i * self.frame_stride as usize).cast::<FrameUniform>();
        if let Some((m, target)) = &mirror {
            uniform = uniform.with_mirror(m, *target);
            let textures = self.bindings.update(&self.ctx.device, slot, true, env, &self.resources);
            let inside = FrameUniform::new(env, &m.camera, shadow.as_ref(), textures, *target, 0).in_mirror(m);
            // SAFETY: with mirrors the buffer holds two uniforms per slot, and the GPU is done with `slot`.
            unsafe { place(FRAMES_IN_FLIGHT + slot).write(inside) };
        }
        // SAFETY: the buffer is mapped, holds one uniform per slot, and the GPU is done with `slot`.
        unsafe { place(slot).write(uniform) };
        let tone_set = self.grade.tone_set(&self.ctx.device, slot, self.post.color_table, &self.resources);
        let record = FrameRecord {
            slot,
            cmd,
            queries: self.queries,
            output_image,
            output_view,
            output_extent,
            output_final,
            scene_set: self.bindings.set(slot),
            mirror: mirror.as_ref().map(|(m, _)| (self.bindings.mirror_set(slot), m.rect)),
            env,
            post: &self.post,
            shadow_map: &self.shadow_map,
            internal: &self.internal,
            pipelines: &self.pipelines,
            resources: &self.resources,
            batcher: &self.batcher,
            levels: &self.levels,
            grade: &self.grade,
            tone_set,
            ui_pass: &self.ui,
            ui: layers.ui,
            particles: self.stats.particles,
        };
        pass::record_frame(&self.ctx.device, &record)?;
        scopes.end(Scope::Record, t);

        let t = scopes.begin();
        let done = match (&self.output, acquired) {
            (Output::Window(sc), Some(i)) => sc.render_done[i as usize],
            _ => vk::Semaphore::null(),
        };
        let semaphores = usize::from(acquired.is_some());
        let wait = [vk::SemaphoreSubmitInfo::default()
            .semaphore(acquire)
            .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)];
        let signal =
            [vk::SemaphoreSubmitInfo::default().semaphore(done).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
        let cmds = [vk::CommandBufferSubmitInfo::default().command_buffer(cmd)];
        let submit = [vk::SubmitInfo2::default()
            .wait_semaphore_infos(&wait[..semaphores])
            .command_buffer_infos(&cmds)
            .signal_semaphore_infos(&signal[..semaphores])];
        // SAFETY: `fence` was waited on; `cmd` is recorded; the semaphores are only passed with a window.
        unsafe {
            self.ctx.device.reset_fences(&[fence]).ctx("vkResetFences")?;
            self.ctx.device.queue_submit2(self.ctx.queue, &submit, fence).ctx("vkQueueSubmit2")?;
        }
        self.drawn = true;
        self.frame += 1;
        self.frames[slot].queried = self.queries != vk::QueryPool::null();
        if let (Output::Window(sc), Some(index)) = (&mut self.output, acquired) {
            let (chains, indices, waits) = ([sc.raw], [index], [done]);
            let present =
                vk::PresentInfoKHR::default().wait_semaphores(&waits).swapchains(&chains).image_indices(&indices);
            // SAFETY: image `index` was acquired above and `done` is signaled by the submit.
            match unsafe { sc.loader.queue_present(self.ctx.queue, &present) } {
                Ok(suboptimal) => sc.needs_recreate |= suboptimal,
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => sc.needs_recreate = true,
                Err(e) => return Err(EngineError::vulkan("vkQueuePresentKHR", e)),
            }
        }
        scopes.end(Scope::SubmitPresent, t);
        self.slot = (slot + 1) % FRAMES_IN_FLIGHT;
        Ok(Outcome::Presented)
    }

    /// Everything that has the size of the 3D image.
    fn resize_targets(&mut self, size: (u32, u32)) -> Result<(), EngineError> {
        self.ctx.wait_idle()?;
        self.internal.resize(&self.ctx, &mut self.allocator, size)?;
        self.grade.resize(&self.ctx, &mut self.allocator, &self.internal.color)?;
        set_targets(&self.ctx, &self.bindings, &self.internal, &self.resources);
        Ok(())
    }

    /// The fence of `slot` must have been waited on.
    fn read_gpu_times(&mut self, slot: usize) -> Result<(), EngineError> {
        if !std::mem::take(&mut self.frames[slot].queried) {
            return Ok(());
        }
        let custom = self.pipelines.forward.len() - FORWARD_VARIANTS.len();
        let count = queries_per_frame(custom);
        let mut all = [0u64; queries_per_frame(MAX_CUSTOM_SHADERS) as usize];
        let t = &mut all[..count as usize];
        let (first, wait) = (slot as u32 * count, vk::QueryResultFlags::TYPE_64);
        // SAFETY: the frame that wrote these queries has finished and `t` holds all of them.
        unsafe { self.ctx.device.get_query_pool_results(self.queries, first, t, wait) }.ctx("vkGetQueryPoolResults")?;
        let ms = |a: usize, b: usize| (t[b].wrapping_sub(t[a]) & self.ctx.ts_mask) as f64 * self.ctx.ts_period / 1e6;
        let mut custom_ms = [0.0; MAX_CUSTOM_SHADERS];
        for (i, out) in custom_ms[..custom].iter_mut().enumerate() {
            *out = ms(3 + i, 4 + i);
        }
        self.gpu_times = Some(GpuTimes {
            total_ms: ms(0, 6 + custom),
            shadow_ms: ms(0, 1),
            mirror_ms: ms(1, 2),
            forward_ms: ms(2, 4 + custom),
            custom_ms,
            sky_ms: ms(3 + custom, 4 + custom),
            post_ms: ms(4 + custom, 5 + custom),
            ui_ms: ms(5 + custom, 6 + custom),
        });
        Ok(())
    }

    /// Last drawn frame of a headless renderer as RGBA8 rows, top to bottom. Waits for the GPU.
    pub fn read_pixels(&mut self) -> Result<Vec<u8>, EngineError> {
        let fail =
            |what| Err(EngineError::new(error::SCREENSHOT_FAILED, "read_pixels", what, "a drawn headless frame"));
        let Output::Headless(image) = &self.output else {
            // A presented swapchain image belongs to the window system and must not be read.
            return fail("windowed renderer");
        };
        if !self.drawn {
            return fail("no frame drawn yet");
        }
        self.ctx.wait_idle()?;
        let vk::Extent2D { width, height } = image.extent;
        let bytes = width as usize * height as usize * 4;
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let device = &self.ctx.device;
        let buffer = self.allocator.create_buffer(device, bytes as u64, usage, MemoryKind::Readback, "readback")?;
        let region = [vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_extent(vk::Extent3D { width, height, depth: 1 })];
        let to_host = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COPY)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)];
        let layout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
        // SAFETY: `draw` left the image in `layout`, and `buffer` holds every pixel.
        let copied = self.ctx.submit_oneshot(|d, cmd| unsafe {
            d.cmd_copy_image_to_buffer(cmd, image.raw, layout, buffer.raw, &region);
            d.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().memory_barriers(&to_host));
        });
        // SAFETY: the copy has finished and the mapping covers `bytes`.
        let pixels = copied.map(|()| unsafe { std::slice::from_raw_parts(buffer.memory.mapped, bytes) }.to_vec());
        self.allocator.destroy_buffer(&self.ctx.device, &buffer);
        pixels
    }

    /// Writes the last drawn frame of a headless renderer as PNG, creating missing directories.
    pub fn save_png(&mut self, path: &Path) -> Result<(), EngineError> {
        let (width, height) = self.output_size();
        let pixels = self.read_pixels()?;
        write_png(path, width, height, &pixels).map_err(|e| {
            EngineError::new(error::SCREENSHOT_FAILED, path.display().to_string(), e.to_string(), "writable .png path")
        })
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        // Nothing sensible is left to do when even waiting fails.
        let _ = self.ctx.wait_idle();
        let device = &self.ctx.device;
        self.pipelines.destroy(device);
        self.internal.destroy(device, &mut self.allocator);
        self.grade.destroy(device, &mut self.allocator);
        self.ui.destroy(device, &mut self.allocator);
        self.bindings.destroy(device);
        self.resources.destroy(device, &mut self.allocator);
        self.allocator.destroy_image(device, &self.shadow_map);
        self.allocator.destroy_buffer(device, &self.frame_buf);
        self.staging.destroy(device, &mut self.allocator);
        self.levels.destroy(device, &mut self.allocator);
        for buffer in [&self.batcher.ring, &self.batcher.bones, &self.particle_buf] {
            self.allocator.destroy_buffer(device, buffer);
        }
        match &mut self.output {
            Output::Window(sc) => sc.destroy(device),
            Output::Headless(image) => self.allocator.destroy_image(device, image),
        }
        // SAFETY: device is idle and these handles are not used again. A null query pool is allowed.
        unsafe {
            device.destroy_query_pool(self.queries, None);
            for f in &self.frames {
                device.destroy_fence(f.fence, None);
                device.destroy_semaphore(f.acquire, None);
            }
        }
        self.allocator.destroy_all(device);
    }
}

fn set_targets(ctx: &VkContext, bindings: &SceneBindings, internal: &InternalTargets, resources: &ResourceStore) {
    let mirror = internal.mirror.as_ref().map(|i| i.view);
    bindings.set_targets(&ctx.device, internal.depth.view, mirror, resources.black_sky.view);
}

fn frame_slot(ctx: &VkContext) -> Result<FrameSlot, EngineError> {
    let cmd_ci = vk::CommandBufferAllocateInfo::default().command_pool(ctx.cmd_pool).command_buffer_count(1);
    let fence_ci = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
    // SAFETY: valid device and pool. The fence starts signaled so the first wait returns.
    unsafe {
        Ok(FrameSlot {
            cmd: ctx.device.allocate_command_buffers(&cmd_ci).ctx("vkAllocateCommandBuffers")?[0],
            fence: ctx.device.create_fence(&fence_ci, None).ctx("vkCreateFence")?,
            acquire: ctx.device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).ctx("vkCreateSemaphore")?,
            queried: false,
        })
    }
}

fn headless_image(ctx: &VkContext, allocator: &mut GpuAllocator, size: (u32, u32)) -> Result<GpuImage, EngineError> {
    let extent = vk::Extent2D { width: size.0, height: size.1 };
    let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
    allocator.create_image(&ctx.device, &ImageDesc::target("headless output", extent, HEADLESS_FORMAT, usage))
}

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path)?), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    // `finish` reports write errors that dropping would hide.
    Ok(writer.finish()?)
}
