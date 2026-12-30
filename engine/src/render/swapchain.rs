//! What the post pass writes to in windowed mode: the swapchain.

use ash::{khr, vk};

use crate::core::error::{EngineError, VkCtx};
use crate::render::context::VkContext;
use crate::render::pass::color_range;

pub(crate) struct WindowSwapchain {
    pub loader: khr::swapchain::Device,
    pub raw: vk::SwapchainKHR,
    /// Chosen once: the post pipeline is built for it at load.
    pub format: vk::SurfaceFormatKHR,
    pub extent: vk::Extent2D,
    pub present_mode: vk::PresentModeKHR,
    pub images: Vec<vk::Image>,
    pub views: Vec<vk::ImageView>,
    pub render_done: Vec<vk::Semaphore>,
    pub needs_recreate: bool,
}

impl WindowSwapchain {
    pub fn new(ctx: &VkContext, initial_size: (u32, u32)) -> Result<Self, EngineError> {
        let (surface_fn, surface) = ctx.surface.as_ref().expect("windowed context has surface");
        let fmt = choose_surface_format(ctx, surface_fn, *surface)?;
        let loader = khr::swapchain::Device::new(&ctx.instance, &ctx.device);
        let mut sc = Self {
            loader,
            raw: vk::SwapchainKHR::null(),
            format: fmt,
            extent: vk::Extent2D::default(),
            present_mode: vk::PresentModeKHR::FIFO,
            images: Vec::new(),
            views: Vec::new(),
            render_done: Vec::new(),
            needs_recreate: true,
        };
        sc.needs_recreate = !sc.recreate(ctx, initial_size)?;
        Ok(sc)
    }

    /// Builds or rebuilds the swapchain. Returns `Ok(false)` when the surface has zero size.
    pub fn recreate(&mut self, ctx: &VkContext, size: (u32, u32)) -> Result<bool, EngineError> {
        if size.0 == 0 || size.1 == 0 {
            return Ok(false);
        }
        let (surface_fn, surface) = ctx.surface.as_ref().expect("windowed context has surface");
        // SAFETY: `ctx.phys` and `surface` live as long as `ctx`.
        let caps = unsafe { surface_fn.get_physical_device_surface_capabilities(ctx.phys, *surface) }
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
        let mut count = caps.min_image_count + 1;
        if caps.max_image_count > 0 {
            count = count.min(caps.max_image_count);
        }
        let alpha = if caps.supported_composite_alpha.contains(vk::CompositeAlphaFlagsKHR::OPAQUE) {
            vk::CompositeAlphaFlagsKHR::OPAQUE
        } else {
            vk::CompositeAlphaFlagsKHR::from_raw(1 << caps.supported_composite_alpha.as_raw().trailing_zeros())
        };
        // SAFETY: idles all frames in flight so old swapchain views and semaphores can be destroyed safely.
        unsafe { ctx.device.device_wait_idle() }.ctx("vkDeviceWaitIdle")?;
        self.destroy_chain_objects(&ctx.device);

        let old = self.raw;
        let ci = vk::SwapchainCreateInfoKHR::default()
            .surface(*surface)
            .min_image_count(count)
            .image_format(self.format.format)
            .image_color_space(self.format.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(caps.current_transform)
            .composite_alpha(alpha)
            .present_mode(self.present_mode)
            .clipped(true)
            .old_swapchain(old);
        // SAFETY: valid swapchain create info; `old` is retired by this call.
        let new = unsafe { self.loader.create_swapchain(&ci, None) }.ctx("vkCreateSwapchainKHR")?;
        if old != vk::SwapchainKHR::null() {
            // SAFETY: device was idled above and `old` was retired.
            unsafe { self.loader.destroy_swapchain(old, None) };
        }
        self.raw = new;
        self.extent = extent;
        // SAFETY: `new` is a live swapchain just created above.
        self.images = unsafe { self.loader.get_swapchain_images(new) }.ctx("vkGetSwapchainImagesKHR")?;
        for &image in &self.images {
            let vci = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(self.format.format)
                .subresource_range(color_range(1, 1));
            // SAFETY: `image` belongs to `self.raw`.
            self.views.push(unsafe { ctx.device.create_image_view(&vci, None) }.ctx("vkCreateImageView")?);
            // SAFETY: valid device.
            self.render_done.push(
                unsafe { ctx.device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
                    .ctx("vkCreateSemaphore")?,
            );
        }
        Ok(true)
    }

    fn destroy_chain_objects(&mut self, device: &ash::Device) {
        // SAFETY: callers wait for device idle before destroying swapchain views and semaphores.
        unsafe {
            for v in self.views.drain(..) {
                device.destroy_image_view(v, None);
            }
            for s in self.render_done.drain(..) {
                device.destroy_semaphore(s, None);
            }
        }
    }

    pub fn destroy(&mut self, device: &ash::Device) {
        self.destroy_chain_objects(device);
        if self.raw != vk::SwapchainKHR::null() {
            // SAFETY: device is idle at teardown and views are already destroyed.
            unsafe { self.loader.destroy_swapchain(self.raw, None) };
            self.raw = vk::SwapchainKHR::null();
        }
    }
}

/// 8-bit UNORM on an sRGB display: the post shader writes sRGB-encoded values itself, because it
/// quantizes in that space.
fn choose_surface_format(
    ctx: &VkContext,
    surface_fn: &khr::surface::Instance,
    surface: vk::SurfaceKHR,
) -> Result<vk::SurfaceFormatKHR, EngineError> {
    // SAFETY: `ctx.phys` and `surface` are valid handles.
    let formats = unsafe { surface_fn.get_physical_device_surface_formats(ctx.phys, surface) }
        .ctx("vkGetPhysicalDeviceSurfaceFormatsKHR")?;
    formats
        .iter()
        .copied()
        .find(|f| {
            matches!(f.format, vk::Format::B8G8R8A8_UNORM | vk::Format::R8G8B8A8_UNORM)
                && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
        })
        .ok_or_else(|| EngineError::vulkan("vkGetPhysicalDeviceSurfaceFormatsKHR", "no 8-bit UNORM sRGB format"))
}
