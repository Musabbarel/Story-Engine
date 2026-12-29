//! Vulkan 1.3 renderer. Draws the 3D scene at a low internal resolution, then one fullscreen pass
//! does tone, dither, color reduction and nearest upscale into a window or an offscreen image.
//!
//! Guide with examples: `docs/ai/render.md`.

mod alloc;
mod context;
mod pass;
mod pipeline;
mod resource;
pub mod scene;
mod submit;
mod swapchain;

use std::path::{Path, PathBuf};

use ash::vk;
use serde::Serialize;
use winit::window::Window;

use crate::core::error::{self, AngineError, VkCtx};
use crate::core::measure::{Scope, Scopes};

pub use context::validation_messages;
pub use pass::{UpscaleRect, upscale_rect};
pub use resource::{
    Material, MaterialDesc, MaterialHandle, Mesh, MeshHandle, TextureArray, TextureArrayDesc, TextureArrayHandle,
    Vertex,
};
pub use submit::{Camera, DrawItem, DrawList, FrameStats};

use alloc::{GpuAllocator, GpuImage, ImageDesc, MemoryKind, Staging};
use context::VkContext;
use pass::{FrameRecord, InternalTargets, QUERIES_PER_FRAME};
use pipeline::{Formats, Pipelines};
use resource::ResourceStore;
use submit::Batcher;
use swapchain::WindowSwapchain;

const FRAMES_IN_FLIGHT: usize = 2;
const HEADLESS_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// The frame was submitted (and queued for display when there is a window).
    Presented,
    /// Nothing was drawn: swapchain was stale or the size was zero.
    Skipped,
}

/// GPU time of one finished frame.
#[derive(Clone, Copy, Debug)]
pub struct GpuTimes {
    pub total_ms: f64,
    pub forward_ms: f64,
    pub post_ms: f64,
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
}

impl Default for PostSettings {
    fn default() -> Self {
        Self { exposure: 1.0, color_levels: 32, dither: 1.0 }
    }
}

/// Fixed at startup. The limits are allocated up front.
#[derive(Clone, Debug)]
pub struct RenderConfig {
    /// 3D resolution, each side at least 1.
    pub internal_size: (u32, u32),
    /// `None` turns the pipeline cache file off.
    pub pipeline_cache: Option<PathBuf>,
    pub max_meshes: usize,
    /// At most 65536.
    pub max_texture_arrays: usize,
    pub max_materials: usize,
    /// All meshes together.
    pub max_vertices: u32,
    /// All meshes together.
    pub max_indices: u32,
    /// Visible draw items per frame.
    pub max_instances: usize,
}

impl Default for RenderConfig {
    fn default() -> Self {
        let cache_dir = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")));
        Self {
            internal_size: (427, 240),
            pipeline_cache: cache_dir.map(|d| d.join("angine").join("pipelines.bin")),
            max_meshes: 4096,
            max_texture_arrays: 64,
            max_materials: 2048,
            max_vertices: 524_288,
            max_indices: 1_572_864,
            max_instances: 8192,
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

pub struct Renderer {
    /// Look of the final pass.
    pub post: PostSettings,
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
    resources: ResourceStore,
    staging: Staging,
    output: Output,
    allocator: GpuAllocator,
    /// Dropped after `Drop::drop` has destroyed everything made from it.
    ctx: VkContext,
}

impl Renderer {
    /// Renders into `window`, which must outlive the renderer.
    pub fn new(window: &Window, config: &RenderConfig) -> Result<Self, AngineError> {
        let size = window.inner_size();
        Self::init(VkContext::new_windowed(window)?, (size.width, size.height), config)
    }

    /// Renders into an offscreen image of `size` (each side at least 1). Needs no display server.
    pub fn headless(size: (u32, u32), config: &RenderConfig) -> Result<Self, AngineError> {
        Self::init(VkContext::new_headless()?, size, config)
    }

    fn init(ctx: VkContext, size: (u32, u32), config: &RenderConfig) -> Result<Self, AngineError> {
        // A failed start ends the program. Leaking the context then is safe; destroying the device
        // while half of its objects are alive is not.
        let ctx = std::mem::ManuallyDrop::new(ctx);
        let mut allocator = GpuAllocator::new(ctx.mem_props);
        let output = if ctx.surface.is_some() {
            Output::Window(WindowSwapchain::new(&ctx, size)?)
        } else {
            Output::Headless(headless_image(&ctx, &mut allocator, size)?)
        };
        let staging = Staging::new(&ctx.device, &mut allocator)?;
        let resources = ResourceStore::new(&ctx, &mut allocator, config)?;
        let internal = InternalTargets::new(&ctx, &mut allocator, config.internal_size)?;
        let formats = Formats {
            internal_color: internal.color.format,
            internal_depth: internal.depth.format,
            output: match &output {
                Output::Window(sc) => sc.format.format,
                Output::Headless(image) => image.format,
            },
        };
        let cache = config.pipeline_cache.as_deref();
        let pipelines = Pipelines::load(&ctx, resources.texture_layout, internal.set_layout, &formats, cache)?;
        let batcher = Batcher::new(&ctx.device, &mut allocator, config.max_instances)?;

        let frames = [frame_slot(&ctx)?, frame_slot(&ctx)?];
        let queries = if ctx.ts_mask == 0 {
            vk::QueryPool::null()
        } else {
            let ci = vk::QueryPoolCreateInfo::default()
                .query_type(vk::QueryType::TIMESTAMP)
                .query_count(QUERIES_PER_FRAME * FRAMES_IN_FLIGHT as u32);
            // SAFETY: valid device.
            unsafe { ctx.device.create_query_pool(&ci, None) }.ctx("vkCreateQueryPool")?
        };
        Ok(Self {
            post: PostSettings::default(),
            stats: FrameStats::default(),
            gpu_times: None,
            drawn: false,
            slot: 0,
            frames,
            queries,
            batcher,
            pipelines,
            internal,
            resources,
            staging,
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
    pub fn create_mesh(&mut self, vertices: &[Vertex], indices: &[u32]) -> Result<MeshHandle, AngineError> {
        self.resources.create_mesh(&self.ctx, &mut self.staging, vertices, indices)
    }

    pub fn destroy_mesh(&mut self, mesh: MeshHandle) -> Result<bool, AngineError> {
        self.resources.destroy_mesh(&self.ctx, mesh)
    }

    pub fn create_texture_array(&mut self, desc: &TextureArrayDesc<'_>) -> Result<TextureArrayHandle, AngineError> {
        self.resources.create_texture_array(&self.ctx, &mut self.allocator, &mut self.staging, desc)
    }

    pub fn destroy_texture_array(&mut self, texture: TextureArrayHandle) -> Result<bool, AngineError> {
        self.resources.destroy_texture_array(&self.ctx, &mut self.allocator, texture)
    }

    pub fn create_material(&mut self, desc: MaterialDesc) -> Result<MaterialHandle, AngineError> {
        self.resources.create_material(desc)
    }

    pub fn destroy_material(&mut self, material: MaterialHandle) -> bool {
        self.resources.destroy_material(material)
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
        let e = match &self.output {
            Output::Window(sc) => sc.extent,
            Output::Headless(image) => image.extent,
        };
        (e.width, e.height)
    }

    pub fn internal_size(&self) -> (u32, u32) {
        let e = self.internal.color.extent;
        (e.width, e.height)
    }

    /// Width / height of the internal image, for `Camera::perspective`.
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
        draws: &DrawList,
        scopes: &mut Scopes,
    ) -> Result<Outcome, AngineError> {
        if size.0 == 0 || size.1 == 0 {
            return Ok(Outcome::Skipped);
        }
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

        let slot = self.slot;
        let FrameSlot { cmd, fence, acquire, .. } = self.frames[slot];
        let t = scopes.begin();
        // SAFETY: `fence` belongs to this device.
        unsafe { self.ctx.device.wait_for_fences(&[fence], true, u64::MAX) }.ctx("vkWaitForFences")?;
        scopes.end(Scope::FenceWait, t);
        self.read_gpu_times(slot)?;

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
                    Err(e) => return Err(AngineError::vulkan("vkAcquireNextImageKHR", e)),
                };
                let i = index as usize;
                (sc.images[i], sc.views[i], sc.extent, vk::ImageLayout::PRESENT_SRC_KHR, Some(index))
            }
            Output::Headless(image) => {
                (image.raw, image.view, image.extent, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, None)
            }
        };

        let t = scopes.begin();
        self.stats = self.batcher.prepare(slot, camera, draws, &self.resources);
        let record = FrameRecord {
            slot,
            cmd,
            queries: self.queries,
            output_image,
            output_view,
            output_extent,
            output_final,
            camera,
            post: &self.post,
            internal: &self.internal,
            pipelines: &self.pipelines,
            resources: &self.resources,
            batcher: &self.batcher,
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
        self.frames[slot].queried = self.queries != vk::QueryPool::null();
        if let (Output::Window(sc), Some(index)) = (&mut self.output, acquired) {
            let (chains, indices, waits) = ([sc.raw], [index], [done]);
            let present =
                vk::PresentInfoKHR::default().wait_semaphores(&waits).swapchains(&chains).image_indices(&indices);
            // SAFETY: image `index` was acquired above and `done` is signaled by the submit.
            match unsafe { sc.loader.queue_present(self.ctx.queue, &present) } {
                Ok(suboptimal) => sc.needs_recreate |= suboptimal,
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => sc.needs_recreate = true,
                Err(e) => return Err(AngineError::vulkan("vkQueuePresentKHR", e)),
            }
        }
        scopes.end(Scope::SubmitPresent, t);
        self.slot = (slot + 1) % FRAMES_IN_FLIGHT;
        Ok(Outcome::Presented)
    }

    /// The fence of `slot` must have been waited on.
    fn read_gpu_times(&mut self, slot: usize) -> Result<(), AngineError> {
        if !std::mem::take(&mut self.frames[slot].queried) {
            return Ok(());
        }
        let mut t = [0u64; QUERIES_PER_FRAME as usize];
        let first = slot as u32 * QUERIES_PER_FRAME;
        // SAFETY: the frame that wrote these queries has finished and `t` holds all of them.
        unsafe { self.ctx.device.get_query_pool_results(self.queries, first, &mut t, vk::QueryResultFlags::TYPE_64) }
            .ctx("vkGetQueryPoolResults")?;
        let ms = |a: u64, b: u64| (b.wrapping_sub(a) & self.ctx.ts_mask) as f64 * self.ctx.ts_period / 1e6;
        self.gpu_times =
            Some(GpuTimes { total_ms: ms(t[0], t[2]), forward_ms: ms(t[0], t[1]), post_ms: ms(t[1], t[2]) });
        Ok(())
    }

    /// Last drawn frame of a headless renderer as RGBA8 rows, top to bottom. Waits for the GPU.
    pub fn read_pixels(&mut self) -> Result<Vec<u8>, AngineError> {
        let fail =
            |what| Err(AngineError::new(error::SCREENSHOT_FAILED, "read_pixels", what, "a drawn headless frame"));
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
    pub fn save_png(&mut self, path: &Path) -> Result<(), AngineError> {
        let (width, height) = self.output_size();
        let pixels = self.read_pixels()?;
        write_png(path, width, height, &pixels).map_err(|e| {
            AngineError::new(error::SCREENSHOT_FAILED, path.display().to_string(), e.to_string(), "writable .png path")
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
        self.resources.destroy(device, &mut self.allocator);
        self.staging.destroy(device, &mut self.allocator);
        self.allocator.destroy_buffer(device, &self.batcher.ring);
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

fn frame_slot(ctx: &VkContext) -> Result<FrameSlot, AngineError> {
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

fn headless_image(ctx: &VkContext, allocator: &mut GpuAllocator, size: (u32, u32)) -> Result<GpuImage, AngineError> {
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
