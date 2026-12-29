//! GPU memory: large `vkAllocateMemory` slabs cut up by a free list, and synchronous staging uploads.
//! Only creating resources can allocate; drawing never does.

use std::ptr;

use ash::{Device, vk};

use crate::core::error::{self, AngineError, VkCtx};
use crate::render::context::VkContext;
use crate::render::pass::{color_range, image_barrier};

const DEVICE_LOCAL_SLAB_BYTES: u64 = 16 * 1024 * 1024;
const UPLOAD_SLAB_BYTES: u64 = 8 * 1024 * 1024;
const READBACK_SLAB_BYTES: u64 = 8 * 1024 * 1024;
const STAGING_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemoryKind {
    /// Geometry, textures, render targets.
    DeviceLocal,
    /// Host visible and coherent, always mapped. Write only: reads can be very slow.
    Upload,
    /// Like `Upload`, but CPU-cached when the GPU offers it.
    Readback,
}

#[derive(Clone, Copy, Debug)]
struct FreeRange {
    offset: u64,
    size: u64,
}

/// First-fit free list over `0..capacity`. Used for memory slabs and for the shared vertex and index buffers.
#[derive(Debug)]
pub(crate) struct RangeAllocator {
    capacity: u64,
    used: u64,
    free: Vec<FreeRange>,
}

impl RangeAllocator {
    pub fn new(capacity: u64) -> Self {
        // Reserved, so that unloading a level during play does not allocate.
        let mut free = Vec::with_capacity(256);
        free.extend((capacity > 0).then_some(FreeRange { offset: 0, size: capacity }));
        Self { capacity, used: 0, free }
    }

    pub fn capacity(&self) -> u64 {
        self.capacity
    }

    pub fn used(&self) -> u64 {
        self.used
    }

    /// `size` and `align` must not be 0.
    pub fn alloc(&mut self, size: u64, align: u64) -> Option<u64> {
        for i in 0..self.free.len() {
            let block = self.free[i];
            let aligned = block.offset.checked_next_multiple_of(align)?;
            let end = aligned.checked_add(size)?;
            let block_end = block.offset + block.size;
            if end <= block_end {
                let prefix = aligned - block.offset;
                let suffix = block_end - end;
                match (prefix > 0, suffix > 0) {
                    (false, false) => {
                        self.free.remove(i);
                    }
                    (true, false) => {
                        self.free[i].size = prefix;
                    }
                    (false, true) => {
                        self.free[i] = FreeRange { offset: end, size: suffix };
                    }
                    (true, true) => {
                        self.free[i].size = prefix;
                        self.free.insert(i + 1, FreeRange { offset: end, size: suffix });
                    }
                }
                self.used += size;
                return Some(aligned);
            }
        }
        None
    }

    pub fn free(&mut self, offset: u64, size: u64) {
        self.used -= size;
        let pos = self.free.partition_point(|r| r.offset < offset);
        self.free.insert(pos, FreeRange { offset, size });
        // Coalesce with next neighbor if contiguous.
        if pos + 1 < self.free.len() && self.free[pos].offset + self.free[pos].size == self.free[pos + 1].offset {
            let next_size = self.free[pos + 1].size;
            self.free[pos].size += next_size;
            self.free.remove(pos + 1);
        }
        // Coalesce with previous neighbor if contiguous.
        if pos > 0 && self.free[pos - 1].offset + self.free[pos - 1].size == self.free[pos].offset {
            let cur_size = self.free[pos].size;
            self.free[pos - 1].size += cur_size;
            self.free.remove(pos);
        }
    }
}

/// A range inside one slab.
#[derive(Clone, Copy)]
pub(crate) struct GpuAlloc {
    slab: usize,
    memory: vk::DeviceMemory,
    offset: u64,
    size: u64,
    /// Null for `DeviceLocal`.
    pub mapped: *mut u8,
}

/// Views plain values as bytes, for uploads and push constants.
///
/// # Safety
/// `T` must have no padding bytes.
pub(crate) unsafe fn as_bytes<T: Copy>(values: &[T]) -> &[u8] {
    // SAFETY: same memory and length; the caller guarantees every byte is initialized.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), size_of_val(values)) }
}

struct Slab {
    memory: vk::DeviceMemory,
    memory_type: u32,
    linear: bool,
    mapped_base: *mut u8,
    ranges: RangeAllocator,
}

pub(crate) struct GpuBuffer {
    pub raw: vk::Buffer,
    pub memory: GpuAlloc,
    pub size: u64,
}

pub(crate) struct GpuImage {
    pub raw: vk::Image,
    pub view: vk::ImageView,
    memory: GpuAlloc,
    pub format: vk::Format,
    pub extent: vk::Extent2D,
    pub layers: u32,
    pub mips: u32,
}

pub(crate) struct ImageDesc<'a> {
    pub label: &'a str,
    pub extent: vk::Extent2D,
    pub layers: u32,
    pub mips: u32,
    pub format: vk::Format,
    pub usage: vk::ImageUsageFlags,
    pub aspect: vk::ImageAspectFlags,
    pub view_type: vk::ImageViewType,
    pub swizzle: vk::ComponentMapping,
}

impl<'a> ImageDesc<'a> {
    /// Single-layer color image without mips.
    pub fn target(label: &'a str, extent: vk::Extent2D, format: vk::Format, usage: vk::ImageUsageFlags) -> Self {
        Self {
            label,
            extent,
            layers: 1,
            mips: 1,
            format,
            usage,
            aspect: vk::ImageAspectFlags::COLOR,
            view_type: vk::ImageViewType::TYPE_2D,
            swizzle: vk::ComponentMapping::default(),
        }
    }
}

pub(crate) struct GpuAllocator {
    mem_props: vk::PhysicalDeviceMemoryProperties,
    slabs: Vec<Slab>,
    slab_bytes: u64,
}

impl GpuAllocator {
    pub fn new(mem_props: vk::PhysicalDeviceMemoryProperties) -> Self {
        Self { mem_props, slabs: Vec::with_capacity(32), slab_bytes: 0 }
    }

    /// Bytes taken from the driver, used or not. Slabs live until shutdown.
    pub fn slab_bytes(&self) -> u64 {
        self.slab_bytes
    }

    pub fn used_bytes(&self) -> u64 {
        self.slabs.iter().map(|s| s.ranges.used()).sum()
    }

    pub fn create_buffer(
        &mut self,
        device: &Device,
        size: u64,
        usage: vk::BufferUsageFlags,
        kind: MemoryKind,
        label: &str,
    ) -> Result<GpuBuffer, AngineError> {
        let bci = vk::BufferCreateInfo::default().size(size).usage(usage).sharing_mode(vk::SharingMode::EXCLUSIVE);
        // SAFETY: valid device and BufferCreateInfo (`size > 0` checked by callers).
        let raw = unsafe { device.create_buffer(&bci, None) }.ctx("vkCreateBuffer")?;
        // SAFETY: `raw` was just created on `device`.
        let req = unsafe { device.get_buffer_memory_requirements(raw) };
        let alloc = match self.suballocate(device, req, kind, true, label) {
            Ok(a) => a,
            Err(e) => {
                // SAFETY: `raw` is not bound or used anywhere yet.
                unsafe { device.destroy_buffer(raw, None) };
                return Err(e);
            }
        };
        // SAFETY: `alloc` satisfies `req` alignment/size/type and is disjoint from all other bindings.
        if let Err(e) = unsafe { device.bind_buffer_memory(raw, alloc.memory, alloc.offset) }.ctx("vkBindBufferMemory")
        {
            // SAFETY: buffer bind failed; destroy buffer and return range to free-list.
            unsafe { device.destroy_buffer(raw, None) };
            self.free(alloc);
            return Err(e);
        }
        Ok(GpuBuffer { raw, memory: alloc, size })
    }

    /// The GPU must be done with `buf`, and `buf` must not be used again.
    pub fn destroy_buffer(&mut self, device: &Device, buf: &GpuBuffer) {
        // SAFETY: see above.
        unsafe { device.destroy_buffer(buf.raw, None) };
        self.free(buf.memory);
    }

    pub fn create_image(&mut self, device: &Device, d: &ImageDesc<'_>) -> Result<GpuImage, AngineError> {
        let ImageDesc { extent, layers, mips, format, .. } = *d;
        let cube = d.view_type == vk::ImageViewType::CUBE;
        // A 3D image has as many slices as it is wide.
        let solid = d.view_type == vk::ImageViewType::TYPE_3D;
        let ici = vk::ImageCreateInfo::default()
            .flags(if cube { vk::ImageCreateFlags::CUBE_COMPATIBLE } else { vk::ImageCreateFlags::empty() })
            .image_type(if solid { vk::ImageType::TYPE_3D } else { vk::ImageType::TYPE_2D })
            .format(format)
            .extent(vk::Extent3D {
                width: extent.width,
                height: extent.height,
                depth: if solid { extent.width } else { 1 },
            })
            .mip_levels(mips)
            .array_layers(layers)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(d.usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        // SAFETY: valid device and ImageCreateInfo.
        let raw = unsafe { device.create_image(&ici, None) }.ctx("vkCreateImage")?;
        // SAFETY: `raw` was just created on `device`.
        let req = unsafe { device.get_image_memory_requirements(raw) };
        let alloc = match self.suballocate(device, req, MemoryKind::DeviceLocal, false, d.label) {
            Ok(a) => a,
            Err(e) => {
                // SAFETY: `raw` is unbound and unused.
                unsafe { device.destroy_image(raw, None) };
                return Err(e);
            }
        };
        // SAFETY: `alloc` comes from a non-linear slab matching `req` alignment, size, and memory type.
        if let Err(e) = unsafe { device.bind_image_memory(raw, alloc.memory, alloc.offset) }.ctx("vkBindImageMemory") {
            // SAFETY: bind failed; destroy unbound image and release range.
            unsafe { device.destroy_image(raw, None) };
            self.free(alloc);
            return Err(e);
        }
        let range = vk::ImageSubresourceRange { aspect_mask: d.aspect, ..color_range(mips, layers) };
        let vci = vk::ImageViewCreateInfo::default()
            .image(raw)
            .view_type(d.view_type)
            .components(d.swizzle)
            .format(format)
            .subresource_range(range);
        // SAFETY: `raw` is bound to valid device memory above.
        let view = match unsafe { device.create_image_view(&vci, None) }.ctx("vkCreateImageView") {
            Ok(v) => v,
            Err(e) => {
                // SAFETY: view creation failed; destroy image and release range.
                unsafe { device.destroy_image(raw, None) };
                self.free(alloc);
                return Err(e);
            }
        };
        Ok(GpuImage { raw, view, memory: alloc, format, extent, layers, mips })
    }

    /// The GPU must be done with `img`, and `img` must not be used again.
    pub fn destroy_image(&mut self, device: &Device, img: &GpuImage) {
        // SAFETY: see above.
        unsafe {
            device.destroy_image_view(img.view, None);
            device.destroy_image(img.raw, None);
        }
        self.free(img.memory);
    }

    fn suballocate(
        &mut self,
        device: &Device,
        req: vk::MemoryRequirements,
        kind: MemoryKind,
        linear: bool,
        label: &str,
    ) -> Result<GpuAlloc, AngineError> {
        let mem_type = self.find_memory_type(req.memory_type_bits, kind).ok_or_else(|| {
            AngineError::new(
                error::GPU_OUT_OF_MEMORY,
                label,
                format!("type_bits={:#x} kind={kind:?}", req.memory_type_bits),
                "matching Vulkan memory type",
            )
        })?;

        for (idx, slab) in self.slabs.iter_mut().enumerate() {
            if slab.memory_type == mem_type
                && slab.linear == linear
                && let Some(offset) = slab.ranges.alloc(req.size, req.alignment)
            {
                let mapped = if slab.mapped_base.is_null() {
                    ptr::null_mut()
                } else {
                    // SAFETY: `offset + req.size <= slab.capacity`, within the persistently mapped slab.
                    unsafe { slab.mapped_base.add(offset as usize) }
                };
                return Ok(GpuAlloc { slab: idx, memory: slab.memory, offset, size: req.size, mapped });
            }
        }

        let default_slab = match kind {
            MemoryKind::DeviceLocal => DEVICE_LOCAL_SLAB_BYTES,
            MemoryKind::Upload => UPLOAD_SLAB_BYTES,
            MemoryKind::Readback => READBACK_SLAB_BYTES,
        };
        let slab_size = req.size.next_power_of_two().max(default_slab);
        let mai = vk::MemoryAllocateInfo::default().allocation_size(slab_size).memory_type_index(mem_type);
        // SAFETY: `mem_type` is a valid index from `self.mem_props`, and `slab_size >= req.size > 0`.
        let memory = unsafe { device.allocate_memory(&mai, None) }.map_err(|r| {
            AngineError::new(
                error::GPU_OUT_OF_MEMORY,
                label,
                format!("vkAllocateMemory({slab_size} B): {r:?}"),
                "available GPU heap memory",
            )
        })?;

        let mapped_base = if matches!(kind, MemoryKind::Upload | MemoryKind::Readback) {
            // SAFETY: Upload and Readback memory types always require `HOST_VISIBLE`, mapped once for slab lifetime.
            match unsafe { device.map_memory(memory, 0, slab_size, vk::MemoryMapFlags::empty()) } {
                Ok(p) => p.cast::<u8>(),
                Err(r) => {
                    // SAFETY: `memory` was just allocated and is unused.
                    unsafe { device.free_memory(memory, None) };
                    return Err(AngineError::vulkan("vkMapMemory", r));
                }
            }
        } else {
            ptr::null_mut()
        };

        let mut ranges = RangeAllocator::new(slab_size);
        let offset = ranges.alloc(req.size, req.alignment).expect("fresh slab fits req.size");
        let mapped = if mapped_base.is_null() {
            ptr::null_mut()
        } else {
            // SAFETY: `offset == 0` and `req.size <= slab_size`.
            unsafe { mapped_base.add(offset as usize) }
        };
        let idx = self.slabs.len();
        self.slab_bytes += slab_size;
        self.slabs.push(Slab { memory, memory_type: mem_type, linear, mapped_base, ranges });
        Ok(GpuAlloc { slab: idx, memory, offset, size: req.size, mapped })
    }

    fn free(&mut self, alloc: GpuAlloc) {
        self.slabs[alloc.slab].ranges.free(alloc.offset, alloc.size);
    }

    fn find_memory_type(&self, type_bits: u32, kind: MemoryKind) -> Option<u32> {
        let count = self.mem_props.memory_type_count as usize;
        let types = &self.mem_props.memory_types[..count];
        let pick = |required: vk::MemoryPropertyFlags, preferred: vk::MemoryPropertyFlags| -> Option<u32> {
            let mut fallback = None;
            for (i, mt) in types.iter().enumerate() {
                if (type_bits & (1u32 << i)) == 0 {
                    continue;
                }
                if mt.property_flags.contains(required | preferred) {
                    return Some(i as u32);
                }
                if fallback.is_none() && mt.property_flags.contains(required) {
                    fallback = Some(i as u32);
                }
            }
            fallback
        };
        match kind {
            MemoryKind::DeviceLocal => pick(vk::MemoryPropertyFlags::DEVICE_LOCAL, vk::MemoryPropertyFlags::empty()),
            MemoryKind::Upload => {
                let req = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
                pick(req, vk::MemoryPropertyFlags::empty())
            }
            MemoryKind::Readback => {
                let req = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
                pick(req, vk::MemoryPropertyFlags::HOST_CACHED)
            }
        }
    }

    pub fn destroy_all(&mut self, device: &Device) {
        for slab in self.slabs.drain(..) {
            // SAFETY: called during Renderer teardown after device_wait_idle and after all buffers/images were destroyed.
            unsafe {
                if !slab.mapped_base.is_null() {
                    device.unmap_memory(slab.memory);
                }
                device.free_memory(slab.memory, None);
            }
        }
        self.slab_bytes = 0;
    }
}

/// Host-visible buffer that uploads go through. Every upload waits for the GPU: for loading only.
pub(crate) struct Staging {
    buf: GpuBuffer,
}

impl Staging {
    pub fn new(device: &Device, allocator: &mut GpuAllocator) -> Result<Self, AngineError> {
        Self::with_size(device, allocator, STAGING_BYTES)
    }

    fn with_size(device: &Device, allocator: &mut GpuAllocator, size: u64) -> Result<Self, AngineError> {
        let usage = vk::BufferUsageFlags::TRANSFER_SRC;
        Ok(Self { buf: allocator.create_buffer(device, size, usage, MemoryKind::Upload, "staging")? })
    }

    /// Copies `data` to the start of the staging buffer. It must fit.
    fn fill(&mut self, data: &[u8]) {
        assert!(data.len() as u64 <= self.buf.size);
        // SAFETY: the buffer is mapped and large enough, and idle because every upload waits for the GPU.
        unsafe { ptr::copy_nonoverlapping(data.as_ptr(), self.buf.memory.mapped, data.len()) };
    }

    /// Uploads to a vertex, index or skin buffer, in pieces when `data` is larger than the staging buffer.
    pub fn upload_buffer(
        &mut self,
        ctx: &VkContext,
        dst: vk::Buffer,
        dst_offset: u64,
        data: &[u8],
    ) -> Result<(), AngineError> {
        let mut at = dst_offset;
        for chunk in data.chunks(self.buf.size as usize) {
            self.fill(chunk);
            let copy = [vk::BufferCopy { src_offset: 0, dst_offset: at, size: chunk.len() as u64 }];
            let visible = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COPY)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .dst_access_mask(vk::AccessFlags2::MEMORY_READ)];
            // SAFETY: the caller allocated `dst_offset..dst_offset + data.len()` in `dst`; the GPU does not read it yet.
            ctx.submit_oneshot(|d, cmd| unsafe {
                d.cmd_copy_buffer(cmd, self.buf.raw, dst, &copy);
                d.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().memory_barriers(&visible));
            })?;
            at += chunk.len() as u64;
        }
        Ok(())
    }

    /// Fills all mips and layers of a new image and makes it readable by fragment shaders.
    pub fn upload_image(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        dst: &GpuImage,
        data: &[u8],
        regions: &[vk::BufferImageCopy],
    ) -> Result<(), AngineError> {
        if data.len() as u64 > self.buf.size {
            let bigger = Self::with_size(&ctx.device, allocator, (data.len() as u64).next_power_of_two())?;
            allocator.destroy_buffer(&ctx.device, &std::mem::replace(self, bigger).buf);
        }
        self.fill(data);
        let written = (vk::PipelineStageFlags2::COPY, vk::AccessFlags2::TRANSFER_WRITE);
        let to_dst = [image_barrier(
            dst.raw,
            color_range(dst.mips, dst.layers),
            (vk::PipelineStageFlags2::NONE, vk::AccessFlags2::NONE),
            written,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        )];
        let to_read = [image_barrier(
            dst.raw,
            color_range(dst.mips, dst.layers),
            written,
            (vk::PipelineStageFlags2::FRAGMENT_SHADER, vk::AccessFlags2::SHADER_SAMPLED_READ),
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        )];
        // SAFETY: `dst` is new and unused, and `regions` were built for `data` and the size of `dst`.
        ctx.submit_oneshot(|d, cmd| unsafe {
            d.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_dst));
            d.cmd_copy_buffer_to_image(cmd, self.buf.raw, dst.raw, vk::ImageLayout::TRANSFER_DST_OPTIMAL, regions);
            d.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&to_read));
        })
    }

    /// The device must be idle.
    pub fn destroy(&self, device: &Device, allocator: &mut GpuAllocator) {
        allocator.destroy_buffer(device, &self.buf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_allocator_aligns_and_coalesces() {
        let mut r = RangeAllocator::new(256);
        let a = r.alloc(10, 1).unwrap();
        let b = r.alloc(32, 16).unwrap();
        let c = r.alloc(20, 8).unwrap();
        assert_eq!(a, 0);
        assert_eq!(b, 16);
        assert_eq!(c, 48);
        assert_eq!(r.used(), 62);

        // Free middle, then neighbors (plus the 6-byte alignment gap between a and b is already free).
        r.free(b, 32);
        r.free(a, 10);
        r.free(c, 20);
        assert_eq!(r.used(), 0);
        // Entire 256-byte range must coalesce back into a single block.
        assert_eq!(r.alloc(256, 64), Some(0));
        assert_eq!(r.alloc(1, 1), None);
    }
}
