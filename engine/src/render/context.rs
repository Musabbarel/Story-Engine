//! Vulkan 1.3 instance, optional surface, device, queue, and one-shot command submission.

use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicU32, Ordering};

use ash::{Device, Entry, Instance, ext, khr, vk};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle};
use winit::window::Window;

use crate::core::error::{self, EngineError, VkCtx};

const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

/// Validation warnings and errors of this process, so reports and tests can prove there were none.
static VALIDATION_MESSAGES: AtomicU32 = AtomicU32::new(0);

pub fn validation_messages() -> u32 {
    VALIDATION_MESSAGES.load(Ordering::Relaxed)
}

unsafe extern "system" fn debug_cb(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _kind: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _user: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: Vulkan loader passes a valid callback data struct with a NUL-terminated message string.
    let msg = unsafe { CStr::from_ptr((*data).p_message) };
    VALIDATION_MESSAGES.fetch_add(1, Ordering::Relaxed);
    eprintln!("[vulkan {severity:?}] {}", msg.to_string_lossy());
    vk::FALSE
}

pub(crate) struct VkContext {
    _entry: Entry,
    pub instance: Instance,
    debug: Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    pub surface: Option<(khr::surface::Instance, vk::SurfaceKHR)>,
    pub phys: vk::PhysicalDevice,
    pub phys_props: vk::PhysicalDeviceProperties,
    pub mem_props: vk::PhysicalDeviceMemoryProperties,
    pub device: Device,
    pub queue: vk::Queue,
    /// BC1 to BC7 textures.
    pub block_textures: bool,
    pub cmd_pool: vk::CommandPool,
    upload_cmd: vk::CommandBuffer,
    upload_fence: vk::Fence,
    pub ts_period: f64,
    pub ts_mask: u64,
    pub device_name: String,
    pub validation: &'static str,
}

impl VkContext {
    pub fn new_windowed(window: &Window) -> Result<Self, EngineError> {
        let win_err = |what: &str| EngineError::new(error::WINDOW_FAILED, what, "no raw handle", "valid handle");
        let display = window.display_handle().map_err(|_| win_err("display handle"))?.as_raw();
        let wh = window.window_handle().map_err(|_| win_err("window handle"))?.as_raw();
        Self::init(Some((display, wh)))
    }

    pub fn new_headless() -> Result<Self, EngineError> {
        Self::init(None)
    }

    fn init(win_handles: Option<(RawDisplayHandle, raw_window_handle::RawWindowHandle)>) -> Result<Self, EngineError> {
        // SAFETY: loads libvulkan dynamically before any Vulkan handles exist.
        let entry = unsafe { Entry::load() }
            .map_err(|e| EngineError::new(error::VULKAN_LOADER_MISSING, "libvulkan.so.1", e.to_string(), "loadable"))?;

        let (instance, debug, validation) = create_instance(&entry, win_handles.map(|(d, _)| d))?;
        let surface = if let Some((display, wh)) = win_handles {
            let surface_fn = khr::surface::Instance::new(&entry, &instance);
            // SAFETY: window handles come from a live Window that outlives Renderer (caller drops Renderer first).
            let raw = unsafe { ash_window::create_surface(&entry, &instance, display, wh, None) }
                .ctx("vkCreateSurfaceKHR")?;
            Some((surface_fn, raw))
        } else {
            None
        };

        let picked = match pick_device(&instance, surface.as_ref()) {
            Ok(p) => p,
            Err(e) => {
                // SAFETY: device was not created; destroy surface, messenger, and instance before returning error.
                unsafe {
                    if let Some((sfn, s)) = surface {
                        sfn.destroy_surface(s, None);
                    }
                    if let Some((loader, m)) = debug {
                        loader.destroy_debug_utils_messenger(m, None);
                    }
                    instance.destroy_instance(None);
                }
                return Err(e);
            }
        };

        let prio = [1.0f32];
        let qci = [vk::DeviceQueueCreateInfo::default().queue_family_index(picked.family).queue_priorities(&prio)];
        let mut f13 = vk::PhysicalDeviceVulkan13Features::default()
            .synchronization2(true)
            .dynamic_rendering(true)
            // What `discard` compiles to. Every Vulkan 1.3 device has it.
            .shader_demote_to_helper_invocation(true);
        let swapchain_ext = [khr::swapchain::NAME.as_ptr()];
        let exts: &[*const i8] = if surface.is_some() { &swapchain_ext } else { &[] };
        // SAFETY: `picked.phys` belongs to `instance`.
        let available = unsafe { instance.get_physical_device_features(picked.phys) };
        let block_textures = available.texture_compression_bc == vk::TRUE;
        let features = vk::PhysicalDeviceFeatures::default().texture_compression_bc(block_textures);
        let dci = vk::DeviceCreateInfo::default()
            .enabled_features(&features)
            .queue_create_infos(&qci)
            .enabled_extension_names(exts)
            .push_next(&mut f13);
        // SAFETY: `picked.phys` is valid and Vulkan 1.3 + sync2 + dynamic_rendering were verified in pick_device.
        let device = unsafe { instance.create_device(picked.phys, &dci, None) }.ctx("vkCreateDevice")?;
        // SAFETY: queue family and queue index 0 were requested in DeviceCreateInfo above.
        let queue = unsafe { device.get_device_queue(picked.family, 0) };
        // SAFETY: `picked.phys` belongs to `instance`.
        let mem_props = unsafe { instance.get_physical_device_memory_properties(picked.phys) };

        // SAFETY: valid device and graphics queue family index.
        let cmd_pool = unsafe {
            device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                    .queue_family_index(picked.family),
                None,
            )
        }
        .ctx("vkCreateCommandPool")?;

        let alloc_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(cmd_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        // SAFETY: `cmd_pool` was created on `device`.
        let upload_cmd = unsafe { device.allocate_command_buffers(&alloc_info) }.ctx("vkAllocateCommandBuffers")?[0];
        // SAFETY: valid device.
        let upload_fence =
            unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) }.ctx("vkCreateFence")?;

        let ts_mask = match picked.ts_bits {
            0 => 0,
            64.. => u64::MAX,
            b => (1u64 << b) - 1,
        };

        Ok(Self {
            _entry: entry,
            instance,
            debug,
            surface,
            phys: picked.phys,
            phys_props: picked.props,
            mem_props,
            device,
            queue,
            block_textures,
            cmd_pool,
            upload_cmd,
            upload_fence,
            ts_period: f64::from(picked.props.limits.timestamp_period),
            ts_mask,
            device_name: picked.name,
            validation,
        })
    }

    pub fn wait_idle(&self) -> Result<(), EngineError> {
        // SAFETY: valid device; the renderer owns the only queue and is not shared between threads.
        unsafe { self.device.device_wait_idle() }.ctx("vkDeviceWaitIdle")
    }

    pub fn format_supports(&self, format: vk::Format, optimal_features: vk::FormatFeatureFlags) -> bool {
        // SAFETY: `self.phys` is a valid physical device of `self.instance`.
        let props = unsafe { self.instance.get_physical_device_format_properties(self.phys, format) };
        props.optimal_tiling_features.contains(optimal_features)
    }

    /// Records commands, submits them and waits until the GPU is done.
    pub fn submit_oneshot(&self, record: impl FnOnce(&Device, vk::CommandBuffer)) -> Result<(), EngineError> {
        let begin = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: `upload_cmd` is only used synchronously on `&self` and waited via `upload_fence` before return.
        unsafe {
            self.device
                .reset_command_buffer(self.upload_cmd, vk::CommandBufferResetFlags::empty())
                .ctx("vkResetCommandBuffer")?;
            self.device.begin_command_buffer(self.upload_cmd, &begin).ctx("vkBeginCommandBuffer")?;
        }
        record(&self.device, self.upload_cmd);
        let cmds = [vk::CommandBufferSubmitInfo::default().command_buffer(self.upload_cmd)];
        let submit = [vk::SubmitInfo2::default().command_buffer_infos(&cmds)];
        // SAFETY: command buffer is open for ending, `upload_fence` is idle, and we wait until completion.
        unsafe {
            self.device.end_command_buffer(self.upload_cmd).ctx("vkEndCommandBuffer")?;
            self.device.reset_fences(&[self.upload_fence]).ctx("vkResetFences")?;
            self.device.queue_submit2(self.queue, &submit, self.upload_fence).ctx("vkQueueSubmit2")?;
            self.device.wait_for_fences(&[self.upload_fence], true, u64::MAX).ctx("vkWaitForFences")?;
        }
        Ok(())
    }
}

impl Drop for VkContext {
    fn drop(&mut self) {
        // SAFETY: callers idle the device and destroy child resources before VkContext drops.
        unsafe {
            let _ = self.device.device_wait_idle();
            self.device.destroy_fence(self.upload_fence, None);
            self.device.destroy_command_pool(self.cmd_pool, None);
            self.device.destroy_device(None);
            if let Some((sfn, s)) = self.surface.take() {
                sfn.destroy_surface(s, None);
            }
            if let Some((loader, messenger)) = self.debug.take() {
                loader.destroy_debug_utils_messenger(messenger, None);
            }
            self.instance.destroy_instance(None);
        }
    }
}

type Created = (Instance, Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>, &'static str);

fn create_instance(entry: &Entry, display: Option<RawDisplayHandle>) -> Result<Created, EngineError> {
    let mut exts: Vec<*const i8> = match display {
        Some(d) => ash_window::enumerate_required_extensions(d).ctx("enumerate_required_extensions")?.to_vec(),
        None => Vec::new(),
    };
    let mut layers: Vec<*const i8> = Vec::new();
    let mut validation = "off_release";
    if cfg!(debug_assertions) {
        // SAFETY: queries installed instance layers from a loaded Vulkan entry.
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
    let app = vk::ApplicationInfo::default().application_name(c"story-engine").api_version(vk::API_VERSION_1_3);
    let ci = vk::InstanceCreateInfo::default()
        .application_info(&app)
        .enabled_extension_names(&exts)
        .enabled_layer_names(&layers);
    // SAFETY: all extension and layer pointers are valid NUL-terminated C strings.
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
        // SAFETY: `VK_EXT_debug_utils` was enabled on `instance` above.
        let m = unsafe { loader.create_debug_utils_messenger(&mci, None) }.ctx("vkCreateDebugUtilsMessengerEXT")?;
        Some((loader, m))
    } else {
        None
    };
    Ok((instance, debug, validation))
}

struct Picked {
    phys: vk::PhysicalDevice,
    props: vk::PhysicalDeviceProperties,
    family: u32,
    name: String,
    ts_bits: u32,
}

fn pick_device(
    instance: &Instance,
    surface: Option<&(khr::surface::Instance, vk::SurfaceKHR)>,
) -> Result<Picked, EngineError> {
    // SAFETY: `instance` is valid.
    let devices = unsafe { instance.enumerate_physical_devices() }.ctx("vkEnumeratePhysicalDevices")?;
    let mut best: Option<(u32, Picked)> = None;
    let mut seen = String::new();
    for pd in devices {
        // SAFETY: `pd` was returned by `enumerate_physical_devices` on `instance`.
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
            // SAFETY: `pd` is valid and `f2` pNext chain lives for the call.
            unsafe { instance.get_physical_device_features2(pd, &mut f2) };
        }
        if f13.synchronization2 == vk::FALSE || f13.dynamic_rendering == vk::FALSE {
            continue;
        }
        if surface.is_some() {
            // SAFETY: `pd` is valid.
            let dev_exts = unsafe { instance.enumerate_device_extension_properties(pd) }.unwrap_or_default();
            let has_swapchain =
                dev_exts.iter().any(|e| e.extension_name_as_c_str().is_ok_and(|n| n == khr::swapchain::NAME));
            if !has_swapchain {
                continue;
            }
        }
        // SAFETY: `pd` is valid.
        let families = unsafe { instance.get_physical_device_queue_family_properties(pd) };
        let family = families.iter().enumerate().find(|(i, q)| {
            if !q.queue_flags.contains(vk::QueueFlags::GRAPHICS) {
                return false;
            }
            match surface {
                // SAFETY: `pd` and `surf` are valid handles from `instance`.
                Some((sfn, surf)) => {
                    unsafe { sfn.get_physical_device_surface_support(pd, *i as u32, *surf) }.unwrap_or(false)
                }
                None => true,
            }
        });
        let Some((fi, q)) = family else { continue };
        let score = match props.device_type {
            vk::PhysicalDeviceType::DISCRETE_GPU => 3,
            vk::PhysicalDeviceType::INTEGRATED_GPU => 2,
            _ => 1,
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, Picked { phys: pd, props, family: fi as u32, name, ts_bits: q.timestamp_valid_bits }));
        }
    }
    let req = if surface.is_some() {
        "Vulkan 1.3 + sync2 + dynamic rendering + present"
    } else {
        "Vulkan 1.3 + sync2 + dynamic rendering + graphics"
    };
    best.map(|(_, d)| d).ok_or_else(|| {
        EngineError::new(
            error::NO_SUITABLE_GPU,
            "vkEnumeratePhysicalDevices",
            format!("seen: {}", seen.trim_end()),
            req,
        )
    })
}
