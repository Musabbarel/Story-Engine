//! Vulkan 1.3 base: instance, device, swapchain, 2 frames in flight.
//! Uses dynamic rendering and synchronization2. It only clears the screen.
//! `render_frame` must not allocate; resize paths may.

use std::ffi::{CStr, c_void};

use ash::{Device, Entry, Instance, ext, khr, vk};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::Window;

use crate::core::error::{self, AngineError, VkCtx};
use crate::core::measure::{Scope, Scopes};

pub const FRAMES_IN_FLIGHT: usize = 2;
const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";
const CLEAR_COLOR: [f32; 4] = [0.02, 0.10, 0.18, 1.0];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Presented,
    /// Nothing was drawn: swapchain was stale or the surface has zero size.
    Skipped,
}

struct Frame {
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    acquire: vk::Semaphore,
    /// Timestamps were written by a submitted frame in this slot.
    queried: bool,
}

pub struct Renderer {
    _entry: Entry,
    instance: Instance,
    debug: Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    surface_fn: khr::surface::Instance,
    surface: vk::SurfaceKHR,
    phys: vk::PhysicalDevice,
    device: Device,
    queue: vk::Queue,
    swapchain_fn: khr::swapchain::Device,
    swapchain: vk::SwapchainKHR,
    extent: vk::Extent2D,
    present_mode: vk::PresentModeKHR,
    images: Vec<vk::Image>,
    views: Vec<vk::ImageView>,
    render_done: Vec<vk::Semaphore>,
    pool: vk::CommandPool,
    frames: [Frame; FRAMES_IN_FLIGHT],
    query_pool: vk::QueryPool,
    /// Nanoseconds per timestamp tick.
    ts_period: f64,
    /// Valid bits of a timestamp; 0 when the queue cannot write timestamps.
    ts_mask: u64,
    current: usize,
    needs_recreate: bool,
    /// GPU time of the most recently finished frame, taken by the caller.
    pub gpu_ns: Option<f64>,
    pub device_name: String,
    /// "enabled", "not_installed" (dev build, layer missing) or "off_release".
    pub validation: &'static str,
}

unsafe extern "system" fn debug_cb(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _kind: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _user: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: the loader passes a valid callback data pointer with a NUL-terminated message.
    let msg = unsafe { CStr::from_ptr((*data).p_message) };
    eprintln!("[vulkan {severity:?}] {}", msg.to_string_lossy());
    vk::FALSE
}

impl Renderer {
    pub fn new(window: &Window) -> Result<Self, AngineError> {
        let win_err = |what: &str| AngineError::new(error::WINDOW_FAILED, what, "no raw handle", "valid handle");
        let display = window.display_handle().map_err(|_| win_err("display handle"))?.as_raw();
        let wh = window.window_handle().map_err(|_| win_err("window handle"))?.as_raw();

        // SAFETY: loads libvulkan; no Vulkan state exists yet.
        let entry = unsafe { Entry::load() }
            .map_err(|e| AngineError::new(error::VULKAN_LOADER_MISSING, "libvulkan.so.1", e.to_string(), "loadable"))?;

        let (instance, debug, validation) = create_instance(&entry, display)?;
        let surface_fn = khr::surface::Instance::new(&entry, &instance);
        // SAFETY: handles come from a live window that outlives the surface (caller drops Renderer first).
        let surface =
            unsafe { ash_window::create_surface(&entry, &instance, display, wh, None) }.ctx("vkCreateSurfaceKHR")?;

        let Picked { phys, family, name, ts_period, ts_bits } = pick_device(&instance, &surface_fn, surface)?;

        let prio = [1.0f32];
        let qci = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&prio)];
        let mut f13 = vk::PhysicalDeviceVulkan13Features::default().synchronization2(true).dynamic_rendering(true);
        let exts = [khr::swapchain::NAME.as_ptr()];
        let dci =
            vk::DeviceCreateInfo::default().queue_create_infos(&qci).enabled_extension_names(&exts).push_next(&mut f13);
        // SAFETY: `phys` is valid and the requested features were verified in pick_device.
        let device = unsafe { instance.create_device(phys, &dci, None) }.ctx("vkCreateDevice")?;
        // SAFETY: family/index 0 was requested above.
        let queue = unsafe { device.get_device_queue(family, 0) };
        let swapchain_fn = khr::swapchain::Device::new(&instance, &device);

        // SAFETY: valid device and family index.
        let pool = unsafe {
            device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                    .queue_family_index(family),
                None,
            )
        }
        .ctx("vkCreateCommandPool")?;
        let alloc = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(FRAMES_IN_FLIGHT as u32);
        // SAFETY: pool is valid.
        let cmds = unsafe { device.allocate_command_buffers(&alloc) }.ctx("vkAllocateCommandBuffers")?;
        let mk_frame = |cmd| -> Result<Frame, AngineError> {
            // SAFETY: valid device; fence starts signaled so the first wait returns at once.
            let fence = unsafe {
                device.create_fence(&vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED), None)
            }
            .ctx("vkCreateFence")?;
            // SAFETY: valid device.
            let acquire = unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
                .ctx("vkCreateSemaphore")?;
            Ok(Frame { cmd, fence, acquire, queried: false })
        };
        let frames = [mk_frame(cmds[0])?, mk_frame(cmds[1])?];

        let ts_mask = match ts_bits {
            0 => 0,
            64.. => u64::MAX,
            b => (1u64 << b) - 1,
        };
        let query_pool = if ts_mask != 0 {
            let ci = vk::QueryPoolCreateInfo::default()
                .query_type(vk::QueryType::TIMESTAMP)
                .query_count(2 * FRAMES_IN_FLIGHT as u32);
            // SAFETY: valid device.
            unsafe { device.create_query_pool(&ci, None) }.ctx("vkCreateQueryPool")?
        } else {
            vk::QueryPool::null()
        };

        let size = window.inner_size();
        let mut r = Self {
            _entry: entry,
            instance,
            debug,
            surface_fn,
            surface,
            phys,
            device,
            queue,
            swapchain_fn,
            swapchain: vk::SwapchainKHR::null(),
            extent: vk::Extent2D::default(),
            present_mode: vk::PresentModeKHR::FIFO,
            images: Vec::new(),
            views: Vec::new(),
            render_done: Vec::new(),
            pool,
            frames,
            query_pool,
            ts_period: f64::from(ts_period),
            ts_mask,
            current: 0,
            needs_recreate: true,
            gpu_ns: None,
            device_name: name,
            validation,
        };
        r.needs_recreate = !r.create_swapchain((size.width, size.height))?;
        Ok(r)
    }

    pub fn extent(&self) -> (u32, u32) {
        (self.extent.width, self.extent.height)
    }

    pub fn present_mode(&self) -> String {
        format!("{:?}", self.present_mode)
    }

    pub fn mark_resized(&mut self) {
        self.needs_recreate = true;
    }

    /// Builds (or rebuilds) the swapchain. Returns false when the surface has zero size.
    fn create_swapchain(&mut self, size: (u32, u32)) -> Result<bool, AngineError> {
        // SAFETY: phys and surface are valid for the lifetime of self.
        let caps = unsafe { self.surface_fn.get_physical_device_surface_capabilities(self.phys, self.surface) }
            .ctx("vkGetPhysicalDeviceSurfaceCapabilitiesKHR")?;
        let extent = if caps.current_extent.width != u32::MAX {
            caps.current_extent
        } else {
            vk::Extent2D {
                width: size.0.clamp(caps.min_image_extent.width, caps.max_image_extent.width),
                height: size.1.clamp(caps.min_image_extent.height, caps.max_image_extent.height),
            }
        };
        if extent.width == 0 || extent.height == 0 {
            return Ok(false);
        }
        // SAFETY: as above.
        let formats = unsafe { self.surface_fn.get_physical_device_surface_formats(self.phys, self.surface) }
            .ctx("vkGetPhysicalDeviceSurfaceFormatsKHR")?;
        let fmt = formats
            .iter()
            .find(|f| f.format == vk::Format::B8G8R8A8_SRGB && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR)
            .or(formats.first())
            .copied()
            .ok_or_else(|| AngineError::vulkan("vkGetPhysicalDeviceSurfaceFormatsKHR", "empty list"))?;
        let mut count = caps.min_image_count + 1;
        if caps.max_image_count > 0 {
            count = count.min(caps.max_image_count);
        }
        let alpha = if caps.supported_composite_alpha.contains(vk::CompositeAlphaFlagsKHR::OPAQUE) {
            vk::CompositeAlphaFlagsKHR::OPAQUE
        } else {
            vk::CompositeAlphaFlagsKHR::from_raw(1 << caps.supported_composite_alpha.as_raw().trailing_zeros())
        };

        // SAFETY: no frame is in flight past this point; views and semaphores of the old chain are idle.
        unsafe { self.device.device_wait_idle() }.ctx("vkDeviceWaitIdle")?;
        self.destroy_chain_objects();

        let old = self.swapchain;
        let ci = vk::SwapchainCreateInfoKHR::default()
            .surface(self.surface)
            .min_image_count(count)
            .image_format(fmt.format)
            .image_color_space(fmt.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(caps.current_transform)
            .composite_alpha(alpha)
            .present_mode(self.present_mode) // FIFO: the only mode the spec guarantees
            .clipped(true)
            .old_swapchain(old);
        // SAFETY: valid create info; old swapchain is retired by this call.
        let new = unsafe { self.swapchain_fn.create_swapchain(&ci, None) }.ctx("vkCreateSwapchainKHR")?;
        if old != vk::SwapchainKHR::null() {
            // SAFETY: device is idle.
            unsafe { self.swapchain_fn.destroy_swapchain(old, None) };
        }
        self.swapchain = new;
        self.extent = extent;
        // SAFETY: swapchain just created.
        self.images = unsafe { self.swapchain_fn.get_swapchain_images(new) }.ctx("vkGetSwapchainImagesKHR")?;
        for &image in &self.images {
            let vci = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(fmt.format)
                .subresource_range(COLOR_RANGE);
            // SAFETY: image belongs to the live swapchain.
            self.views.push(unsafe { self.device.create_image_view(&vci, None) }.ctx("vkCreateImageView")?);
            // SAFETY: valid device.
            self.render_done.push(
                unsafe { self.device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
                    .ctx("vkCreateSemaphore")?,
            );
        }
        Ok(true)
    }

    fn destroy_chain_objects(&mut self) {
        // SAFETY (all below): callers made the device idle; handles were created by this device.
        for v in self.views.drain(..) {
            unsafe { self.device.destroy_image_view(v, None) };
        }
        for s in self.render_done.drain(..) {
            unsafe { self.device.destroy_semaphore(s, None) };
        }
    }

    /// Renders one frame. Allocation-free on the steady-state path.
    pub fn render_frame(&mut self, size: (u32, u32), scopes: &mut Scopes) -> Result<Outcome, AngineError> {
        if size.0 == 0 || size.1 == 0 {
            return Ok(Outcome::Skipped);
        }
        if self.needs_recreate {
            if !self.create_swapchain(size)? {
                return Ok(Outcome::Skipped);
            }
            self.needs_recreate = false;
        }
        let f = self.current;
        let (fence, acquire, cmd) = (self.frames[f].fence, self.frames[f].acquire, self.frames[f].cmd);

        let t = scopes.begin();
        // SAFETY: fence belongs to this device.
        unsafe { self.device.wait_for_fences(&[fence], true, u64::MAX) }.ctx("vkWaitForFences")?;
        scopes.end(Scope::FenceWait, t);
        self.read_gpu_time(f);

        let t = scopes.begin();
        // SAFETY: swapchain and semaphore are valid; the semaphore is unsignaled (last use finished by the fence).
        let acquired =
            unsafe { self.swapchain_fn.acquire_next_image(self.swapchain, u64::MAX, acquire, vk::Fence::null()) };
        scopes.end(Scope::Acquire, t);
        let index = match acquired {
            Ok((i, suboptimal)) => {
                self.needs_recreate |= suboptimal;
                i as usize
            }
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                self.needs_recreate = true;
                return Ok(Outcome::Skipped);
            }
            Err(e) => return Err(AngineError::vulkan("vkAcquireNextImageKHR", e)),
        };

        let t = scopes.begin();
        self.record(f, cmd, index)?;
        scopes.end(Scope::Record, t);

        let t = scopes.begin();
        let done = self.render_done[index];
        let wait = [vk::SemaphoreSubmitInfo::default()
            .semaphore(acquire)
            .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)];
        let signal =
            [vk::SemaphoreSubmitInfo::default().semaphore(done).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
        let cmds = [vk::CommandBufferSubmitInfo::default().command_buffer(cmd)];
        let submit = [vk::SubmitInfo2::default()
            .wait_semaphore_infos(&wait)
            .command_buffer_infos(&cmds)
            .signal_semaphore_infos(&signal)];
        // SAFETY: fence was waited on, so it is signaled and may be reset; all handles are valid.
        unsafe {
            self.device.reset_fences(&[fence]).ctx("vkResetFences")?;
            self.device.queue_submit2(self.queue, &submit, fence).ctx("vkQueueSubmit2")?;
        }
        self.frames[f].queried = self.ts_mask != 0;

        let chains = [self.swapchain];
        let indices = [index as u32];
        let waits = [done];
        let present = vk::PresentInfoKHR::default().wait_semaphores(&waits).swapchains(&chains).image_indices(&indices);
        // SAFETY: image `index` was acquired and its render work is queued.
        match unsafe { self.swapchain_fn.queue_present(self.queue, &present) } {
            Ok(suboptimal) => self.needs_recreate |= suboptimal,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => self.needs_recreate = true,
            Err(e) => return Err(AngineError::vulkan("vkQueuePresentKHR", e)),
        }
        scopes.end(Scope::SubmitPresent, t);
        self.current = (f + 1) % FRAMES_IN_FLIGHT;
        Ok(Outcome::Presented)
    }

    fn record(&self, f: usize, cmd: vk::CommandBuffer, index: usize) -> Result<(), AngineError> {
        let d = &self.device;
        let image = self.images[index];
        let q0 = (2 * f) as u32;
        let barrier = |old, new, src_access, dst_access| {
            [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(src_access)
                .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(dst_access)
                .old_layout(old)
                .new_layout(new)
                .image(image)
                .subresource_range(COLOR_RANGE)]
        };
        let to_draw = barrier(
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            vk::AccessFlags2::NONE,
            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
        );
        let to_present = barrier(
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            vk::ImageLayout::PRESENT_SRC_KHR,
            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            vk::AccessFlags2::NONE,
        );
        let attach = [vk::RenderingAttachmentInfo::default()
            .image_view(self.views[index])
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: CLEAR_COLOR } })];
        let rendering = vk::RenderingInfo::default()
            .render_area(vk::Rect2D { offset: vk::Offset2D::default(), extent: self.extent })
            .layer_count(1)
            .color_attachments(&attach);
        let begin = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);

        // SAFETY (whole block): cmd is idle (its fence was waited) and recorded by this thread only.
        unsafe {
            d.begin_command_buffer(cmd, &begin).ctx("vkBeginCommandBuffer")?;
            if self.ts_mask != 0 {
                d.cmd_reset_query_pool(cmd, self.query_pool, q0, 2);
                d.cmd_write_timestamp2(cmd, vk::PipelineStageFlags2::ALL_COMMANDS, self.query_pool, q0);
            }
            d.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_draw));
            d.cmd_begin_rendering(cmd, &rendering);
            d.cmd_end_rendering(cmd);
            d.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_present));
            if self.ts_mask != 0 {
                d.cmd_write_timestamp2(cmd, vk::PipelineStageFlags2::ALL_COMMANDS, self.query_pool, q0 + 1);
            }
            d.end_command_buffer(cmd).ctx("vkEndCommandBuffer")?;
        }
        Ok(())
    }

    /// Reads the timestamps of the finished frame in slot `f` without waiting.
    fn read_gpu_time(&mut self, f: usize) {
        if !self.frames[f].queried {
            return;
        }
        // Each query yields [value, availability]; the fence already guarantees completion.
        let mut r = [[0u64; 2]; 2];
        let flags = vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WITH_AVAILABILITY;
        // SAFETY: pool is valid and `r` is 2 queries x 16 bytes, matching the stride.
        let res = unsafe { self.device.get_query_pool_results(self.query_pool, (2 * f) as u32, &mut r, flags) };
        if matches!(res, Ok(()) | Err(vk::Result::NOT_READY)) && r[0][1] != 0 && r[1][1] != 0 {
            let ticks = r[1][0].wrapping_sub(r[0][0]) & self.ts_mask;
            self.gpu_ns = Some(ticks as f64 * self.ts_period);
        }
    }
}

const COLOR_RANGE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

impl Drop for Renderer {
    fn drop(&mut self) {
        // SAFETY (whole block): device is idled first, then objects are destroyed children-first.
        unsafe {
            let _ = self.device.device_wait_idle();
            self.destroy_chain_objects();
            if self.swapchain != vk::SwapchainKHR::null() {
                self.swapchain_fn.destroy_swapchain(self.swapchain, None);
            }
            if self.query_pool != vk::QueryPool::null() {
                self.device.destroy_query_pool(self.query_pool, None);
            }
            for fr in &self.frames {
                self.device.destroy_fence(fr.fence, None);
                self.device.destroy_semaphore(fr.acquire, None);
            }
            self.device.destroy_command_pool(self.pool, None);
            self.device.destroy_device(None);
            self.surface_fn.destroy_surface(self.surface, None);
            if let Some((loader, messenger)) = self.debug.take() {
                loader.destroy_debug_utils_messenger(messenger, None);
            }
            self.instance.destroy_instance(None);
        }
    }
}

type Created = (Instance, Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>, &'static str);

fn create_instance(entry: &Entry, display: raw_window_handle::RawDisplayHandle) -> Result<Created, AngineError> {
    let mut exts: Vec<*const i8> =
        ash_window::enumerate_required_extensions(display).ctx("enumerate_required_extensions")?.to_vec();
    let mut layers: Vec<*const i8> = Vec::new();
    let mut validation = "off_release";
    if cfg!(debug_assertions) {
        // SAFETY: plain query on a loaded entry.
        let avail = unsafe { entry.enumerate_instance_layer_properties() }.ctx("vkEnumerateInstanceLayerProperties")?;
        if avail.iter().any(|l| l.layer_name_as_c_str().is_ok_and(|n| n == VALIDATION_LAYER)) {
            layers.push(VALIDATION_LAYER.as_ptr());
            exts.push(ext::debug_utils::NAME.as_ptr());
            validation = "enabled";
        } else {
            validation = "not_installed";
            eprintln!(
                "note: dev build, but {} is not installed; running WITHOUT Vulkan validation. \
                 Install it (Arch/CachyOS: vulkan-validation-layers) to catch API misuse.",
                VALIDATION_LAYER.to_string_lossy()
            );
        }
    }
    let app = vk::ApplicationInfo::default().application_name(c"angine").api_version(vk::API_VERSION_1_3);
    let ci = vk::InstanceCreateInfo::default()
        .application_info(&app)
        .enabled_extension_names(&exts)
        .enabled_layer_names(&layers);
    // SAFETY: extension and layer name pointers are 'static C strings or ash constants.
    let instance = unsafe { entry.create_instance(&ci, None) }.ctx("vkCreateInstance")?;
    let debug = if validation == "enabled" {
        let loader = ext::debug_utils::Instance::new(entry, &instance);
        let mci = vk::DebugUtilsMessengerCreateInfoEXT::default()
            .message_severity(
                vk::DebugUtilsMessageSeverityFlagsEXT::WARNING | vk::DebugUtilsMessageSeverityFlagsEXT::ERROR,
            )
            .message_type(
                vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                    | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                    | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
            )
            .pfn_user_callback(Some(debug_cb));
        // SAFETY: debug_utils was enabled with the layer above.
        let m = unsafe { loader.create_debug_utils_messenger(&mci, None) }.ctx("vkCreateDebugUtilsMessengerEXT")?;
        Some((loader, m))
    } else {
        None
    };
    Ok((instance, debug, validation))
}

struct Picked {
    phys: vk::PhysicalDevice,
    family: u32,
    name: String,
    /// Nanoseconds per timestamp tick.
    ts_period: f32,
    ts_bits: u32,
}

fn pick_device(
    instance: &Instance,
    surface_fn: &khr::surface::Instance,
    surface: vk::SurfaceKHR,
) -> Result<Picked, AngineError> {
    // SAFETY (all queries below): `instance` and `surface` are valid.
    let devices = unsafe { instance.enumerate_physical_devices() }.ctx("vkEnumeratePhysicalDevices")?;
    let mut best: Option<(u32, Picked)> = None;
    let mut seen = String::new();
    for pd in devices {
        let props = unsafe { instance.get_physical_device_properties(pd) };
        let name = props.device_name_as_c_str().map(|c| c.to_string_lossy().into_owned()).unwrap_or_default();
        seen.push_str(&format!(
            "{name} (api {}.{}) ",
            vk::api_version_major(props.api_version),
            vk::api_version_minor(props.api_version)
        ));
        if props.api_version < vk::API_VERSION_1_3 {
            continue;
        }
        let mut f13 = vk::PhysicalDeviceVulkan13Features::default();
        {
            let mut f2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut f13);
            unsafe { instance.get_physical_device_features2(pd, &mut f2) };
        }
        if f13.synchronization2 == vk::FALSE || f13.dynamic_rendering == vk::FALSE {
            continue;
        }
        let families = unsafe { instance.get_physical_device_queue_family_properties(pd) };
        let family = families.iter().enumerate().find(|(i, q)| {
            q.queue_flags.contains(vk::QueueFlags::GRAPHICS)
                && unsafe { surface_fn.get_physical_device_surface_support(pd, *i as u32, surface) }.unwrap_or(false)
        });
        let Some((fi, q)) = family else { continue };
        let score = match props.device_type {
            vk::PhysicalDeviceType::DISCRETE_GPU => 3,
            vk::PhysicalDeviceType::INTEGRATED_GPU => 2,
            _ => 1,
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((
                score,
                Picked {
                    phys: pd,
                    family: fi as u32,
                    name,
                    ts_period: props.limits.timestamp_period,
                    ts_bits: q.timestamp_valid_bits,
                },
            ));
        }
    }
    best.map(|(_, d)| d).ok_or_else(|| {
        AngineError::new(
            error::NO_SUITABLE_GPU,
            "vkEnumeratePhysicalDevices",
            format!("seen: {}", seen.trim_end()),
            "Vulkan 1.3 + sync2 + dynamic rendering + present",
        )
    })
}
