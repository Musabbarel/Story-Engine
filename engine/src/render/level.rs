//! Loading a package while the game runs. A thread of its own reads, checks and prepares the file; `draw` then
//! copies a limited number of bytes per frame to the GPU.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use ash::{Device, vk};
use glam::Mat4;

use crate::core::error::{self, AngineError};
use crate::package::{MaterialRec, NONE, Package, PackageSkin, TextureRec};
use crate::render::FRAMES_IN_FLIGHT;
use crate::render::alloc::{GpuAllocator, GpuBuffer, GpuImage, ImageDesc, MemoryKind, as_bytes};
use crate::render::baked::{self, LevelLight, LightImage, MAX_ZONES, PreparedZones};
use crate::render::context::VkContext;
use crate::render::lod::coarse_indices;
use crate::render::material::{MaterialDesc, NormalMap, Reflective, Texture};
use crate::render::pass::{color_range, image_barrier};
use crate::render::resource::{
    BlockFormat, Cubemap, HDR_FORMAT, Lightmap, MaterialHandle, Mesh, MeshDesc, MeshHandle, ResourceStore, SkinVertex,
    SkyTexture, TextureArrayHandle, Vertex, block_format, sampled,
};
use crate::render::submit::{Baked, DrawItem};

/// Files that can wait for the loader thread.
const QUEUE: usize = 8;
/// Meshes with fewer triangles get no coarse level.
const LOD_FROM: u32 = 64;
/// Copy commands per frame, reserved so that a frame does not allocate.
const COPIES: usize = 512;

/// A loaded package. Give it back with `Renderer::unload_level`.
pub struct Level {
    /// Without vertices, indices, textures and light data: those are on the GPU.
    pub package: Package,
    /// In the order of `package.meshes`.
    pub meshes: Vec<MeshHandle>,
    /// In the order of `package.materials`, then a plain one for meshes without.
    pub materials: Vec<MaterialHandle>,
    /// In the order of `package.instances`, ready to push: set `casts_shadow` and `pose` as needed, and `baked` for
    /// what is not in the lightmap. The place of a skinned one is that of its skeleton.
    pub items: Vec<DrawItem>,
    /// By skin number.
    pub skins: Vec<PackageSkin>,
    /// `None` when the package was made without baking.
    pub light: Option<LevelLight>,
    textures: Vec<TextureArrayHandle>,
}

/// An image to make and fill.
struct ImagePlan {
    format: vk::Format,
    /// Side of a compressed block in pixels, 1 without compression, and its bytes.
    block: (u32, u32),
    view: vk::ImageViewType,
    width: u32,
    height: u32,
    mips: u32,
    /// Position of each layer in `Prepared::texels`; its mips follow each other, largest first.
    layers: Vec<usize>,
}

impl ImagePlan {
    /// Textures of one size and format share an array.
    fn holds(&self, t: &TextureRec, format: vk::Format) -> bool {
        self.format == format && (self.width, self.height, self.mips) == (t.width, t.height, t.mips)
    }

    /// Appends the pixels of baked light.
    fn light(image: LightImage, format: vk::Format, view: vk::ImageViewType, texels: &mut Vec<u8>) -> Self {
        let LightImage { size: (width, height), mips, layers, texels: words } = image;
        let (start, one) = (texels.len(), words.len() * 4 / layers as usize);
        // SAFETY: `u32` has no padding.
        texels.extend_from_slice(unsafe { as_bytes(&words) });
        let layers = (0..layers as usize).map(|i| start + i * one).collect();
        Self { format, block: (1, 4), view, width, height, mips, layers }
    }
}

/// Everything about a file that can be done without the GPU.
struct Prepared {
    vertices: Vec<u8>,
    indices: Vec<u8>,
    skin: Vec<u8>,
    texels: Vec<u8>,
    meshes: Vec<Mesh>,
    /// Texture arrays, then with baked light: lightmap color, lightmap direction, sky, a cubemap per zone.
    images: Vec<ImagePlan>,
    /// How many of them are texture arrays.
    arrays: usize,
    /// Array and layer by texture number.
    places: Vec<(u32, u32)>,
    /// Zones, pages and light layers of the lightmap.
    light: Option<(PreparedZones, u32, u32)>,
    /// How each item is lit.
    baked: Vec<Baked>,
    /// Reserved, so that the last step allocates nothing.
    level: Level,
}

fn prepare(path: &std::path::Path) -> Result<Prepared, AngineError> {
    let mut package = Package::load(path)?;
    let skins = (0..package.skin_count()).map(|i| package.skin(i)).collect::<Result<Vec<_>, _>>()?;
    let mut indices = Vec::with_capacity(package.indices.len() * 5 / 4);
    let mut skin = Vec::with_capacity(package.skin_vertices.len());
    let mut meshes = Vec::with_capacity(package.meshes.len());
    // Baked light sits in many small charts, and a coarse triangle would span several of them.
    let baked = baked::places(&package);
    let mut mapped = vec![false; package.meshes.len()];
    for (i, light) in package.instances.iter().zip(&baked) {
        mapped[i.mesh as usize] |= matches!(light, Baked::Lightmap { .. });
    }
    for (m, mapped) in package.meshes.iter().zip(mapped) {
        let (vertices, full) = (package.mesh_vertices(m), package.mesh_indices(m));
        let low = if m.index_count / 3 >= LOD_FROM && !mapped { coarse_indices(&vertices, &full) } else { Vec::new() };
        let mut bones = Vec::new();
        if m.skin != NONE {
            let remap = &skins[m.skin as usize].remap;
            let bytes = &package.skin_vertices[m.first_skin as usize * 8..][..m.vertex_count as usize * 8];
            bones.extend(bytes.as_chunks::<8>().0.iter().map(|&[a, b, c, d, w0, w1, w2, w3]| SkinVertex {
                joints: [a, b, c, d].map(|j| remap[usize::from(j)]),
                weights: [w0, w1, w2, w3],
            }));
        }
        let desc = MeshDesc { vertices: &vertices, indices: &full, low_indices: &low, skin: &bones };
        meshes.push(Mesh::new(&desc).map_err(|mut e| {
            e.subject = format!("{}: mesh {}", path.display(), package.name(m.name));
            e
        })?);
        // SAFETY: `u32` and `SkinVertex` have no padding.
        let parts = unsafe { [as_bytes(&full), as_bytes(&low), as_bytes(&bones)] };
        indices.extend_from_slice(parts[0]);
        indices.extend_from_slice(parts[1]);
        skin.extend_from_slice(parts[2]);
    }

    let mut images: Vec<ImagePlan> = Vec::new();
    let mut places = Vec::with_capacity(package.textures.len());
    for t in &package.textures {
        let format = match t.format {
            1 => BlockFormat::Bc1,
            3 => BlockFormat::Bc3,
            _ => BlockFormat::Bc5,
        };
        // Normal maps are never colors, whatever the file says.
        let vk_format =
            block_format(format, t.srgb != 0 && format != BlockFormat::Bc5).expect("not a color normal map");
        let at = images.iter().position(|a| a.holds(t, vk_format)).unwrap_or_else(|| {
            images.push(ImagePlan {
                format: vk_format,
                block: (4, format.mip_bytes(4, 4) as u32),
                view: vk::ImageViewType::TYPE_2D_ARRAY,
                width: t.width,
                height: t.height,
                mips: t.mips,
                layers: Vec::new(),
            });
            images.len() - 1
        });
        places.push((at as u32, images[at].layers.len() as u32));
        images[at].layers.push(t.offset as usize);
    }
    if package.lighting.len() > MAX_ZONES {
        let what = format!("{}: zones with baked light", path.display());
        let (n, limit) = (package.lighting.len().to_string(), MAX_ZONES.to_string());
        return Err(AngineError::new(error::RESOURCE_POOL_FULL, what, n, limit));
    }
    let arrays = images.len();
    let (vertices, mut texels) = (std::mem::take(&mut package.vertices), std::mem::take(&mut package.texture_data));
    let light = baked::prepare(&package).map(|l| {
        let array = vk::ImageViewType::TYPE_2D_ARRAY;
        let mut add = |image, format, view| images.push(ImagePlan::light(image, format, view, &mut texels));
        add(l.color, HDR_FORMAT, array);
        add(l.direction, vk::Format::R8G8B8A8_UNORM, array);
        add(l.sky, HDR_FORMAT, vk::ImageViewType::TYPE_2D);
        l.cubes.into_iter().for_each(|c| add(c, HDR_FORMAT, vk::ImageViewType::CUBE));
        (l.zones, l.pages, l.light_layers)
    });
    package.light_data = Vec::new();
    (package.indices, package.skin_vertices) = (Vec::new(), Vec::new());
    let level = Level {
        meshes: Vec::with_capacity(meshes.len()),
        materials: Vec::with_capacity(package.materials.len() + 1),
        items: Vec::with_capacity(package.instances.len()),
        textures: Vec::with_capacity(arrays),
        light: None,
        skins,
        package,
    };
    Ok(Prepared { vertices, indices, skin, texels, meshes, arrays, images, places, light, baked, level })
}

/// Next bytes to copy.
#[derive(Default)]
struct Cursor {
    /// Bytes done of vertices, indices, skin.
    buffers: [usize; 3],
    image: usize,
    layer: usize,
    mip: u32,
    /// Rows of blocks done in this mip.
    row: u32,
    /// Bytes done in this layer, up to this mip.
    offset: usize,
}

struct Job {
    data: Box<Prepared>,
    /// Bytes in front of this level's part of the vertex, index and skin buffer.
    base: [u64; 3],
    at: Cursor,
}

impl Job {
    /// All bytes were handed to the GPU.
    fn done(&self) -> bool {
        let d = &self.data;
        self.at.image == d.images.len() && self.at.buffers == [d.vertices.len(), d.indices.len(), d.skin.len()]
    }
}

type Loaded = Result<Box<Prepared>, AngineError>;

pub(crate) struct Levels {
    requests: SyncSender<PathBuf>,
    loaded: Receiver<Loaded>,
    job: Option<Job>,
    /// Images of the job made so far.
    images: Vec<GpuImage>,
    ready: Vec<Result<Level, AngineError>>,
    /// Unloaded levels, and the number of the first frame that does not use them.
    retired: Vec<(u64, Level)>,
    /// Images of their baked light, whose handles are stale at once, with the same number.
    retired_images: Vec<(u64, GpuImage)>,
    /// `limit` bytes per slot, always mapped.
    staging: GpuBuffer,
    limit: usize,
    // Copies of the frame being recorded.
    buffer_copies: Vec<(vk::Buffer, vk::BufferCopy)>,
    image_copies: Vec<(vk::Image, vk::BufferImageCopy)>,
    new_images: Vec<vk::ImageMemoryBarrier2<'static>>,
    done_images: Vec<vk::ImageMemoryBarrier2<'static>>,
}

/// Largest block and the alignment that copies into images need.
const BLOCK: usize = 16;

impl Levels {
    pub fn new(
        device: &Device,
        allocator: &mut GpuAllocator,
        limit: usize,
        max_arrays: usize,
    ) -> Result<Self, AngineError> {
        // One row of blocks of the largest texture must fit.
        let limit = limit.max(64 << 10).next_multiple_of(BLOCK);
        let usage = vk::BufferUsageFlags::TRANSFER_SRC;
        let staging = allocator.create_buffer(
            device,
            (limit * FRAMES_IN_FLIGHT) as u64,
            usage,
            MemoryKind::Upload,
            "level ring",
        )?;
        let (requests, inbox) = sync_channel::<PathBuf>(QUEUE);
        let (outbox, loaded) = sync_channel::<Loaded>(QUEUE);
        // Ends when the renderer drops its side of the channels.
        let work = move || {
            for path in inbox {
                if outbox.send(prepare(&path).map(Box::new)).is_err() {
                    break;
                }
            }
        };
        let spawned = std::thread::Builder::new().name("level loader".into()).spawn(work);
        spawned.map_err(|e| {
            AngineError::new(error::LEVEL_THREAD, "level loader", e.to_string(), "a thread for loading levels")
        })?;
        Ok(Self {
            requests,
            loaded,
            job: None,
            // Lightmap color and direction, sky, a cubemap per zone.
            images: Vec::with_capacity(max_arrays + 3 + MAX_ZONES),
            ready: Vec::with_capacity(QUEUE),
            retired: Vec::with_capacity(QUEUE),
            retired_images: Vec::with_capacity(QUEUE * (3 + MAX_ZONES)),
            staging,
            limit,
            buffer_copies: Vec::with_capacity(COPIES),
            image_copies: Vec::with_capacity(COPIES),
            new_images: Vec::with_capacity(COPIES),
            done_images: Vec::with_capacity(COPIES),
        })
    }

    pub fn request(&self, path: PathBuf) -> Result<(), AngineError> {
        self.requests.try_send(path).map_err(|_| {
            let limit = QUEUE.to_string();
            AngineError::new(error::RESOURCE_POOL_FULL, "levels waiting to load", format!("{limit} + 1"), limit)
        })
    }

    pub fn take(&mut self) -> Option<Result<Level, AngineError>> {
        (!self.ready.is_empty()).then(|| self.ready.remove(0))
    }

    /// `frame` = number of the next frame to draw.
    pub fn retire(&mut self, resources: &mut ResourceStore, frame: u64, level: Level) {
        // Every descriptor set names all textures. Leaving the list now means that no new frame names these.
        level.textures.iter().for_each(|&t| resources.unlist_texture(t));
        if let Some(light) = &level.light {
            let images = light.take_images(resources);
            self.retired_images.extend(images.map(|image| (frame, image)));
        }
        self.retired.push((frame, level));
    }

    /// Work of one frame, before anything is recorded: frees what no frame uses any more, and fills the staging
    /// buffer of `slot`, whose fence must have been waited on.
    pub fn step(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        resources: &mut ResourceStore,
        frame: u64,
        slot: usize,
    ) {
        for list in [&mut self.new_images, &mut self.done_images] {
            list.clear();
        }
        self.buffer_copies.clear();
        self.image_copies.clear();
        // Frames up to `frame - FRAMES_IN_FLIGHT` are finished. One frame more, for a draw list that was filled
        // before the level was given back.
        let done = |retired: u64| retired + (FRAMES_IN_FLIGHT as u64) < frame;
        while let Some(i) = self.retired_images.iter().position(|r| done(r.0)) {
            let image = self.retired_images.swap_remove(i).1;
            allocator.destroy_image(&ctx.device, &image);
        }
        while let Some(i) = self.retired.iter().position(|r| done(r.0)) {
            let level = self.retired.swap_remove(i).1;
            free(ctx, allocator, resources, &level);
        }
        if self.job.is_none() {
            match self.loaded.try_recv() {
                Ok(Ok(data)) => match start(ctx, resources, data) {
                    Ok(job) => self.job = Some(job),
                    Err(e) => self.ready.push(Err(e)),
                },
                Ok(Err(e)) => self.ready.push(Err(e)),
                Err(_) => {}
            }
        }
        let Some(job) = &mut self.job else { return };
        if job.done() {
            // The last copies went to the GPU with the frame before.
            let job = self.job.take().expect("looked at above");
            self.ready.push(finish(ctx, allocator, resources, *job.data, &mut self.images));
            return;
        }
        if let Err(e) = self.fill(ctx, allocator, resources, slot) {
            let job = self.job.take().expect("still there");
            // Copies into these may have been recorded in frames that still run.
            let _ = ctx.wait_idle();
            self.images.drain(..).for_each(|i| allocator.destroy_image(&ctx.device, &i));
            job.data.meshes.iter().for_each(|m| resources.free_mesh(m));
            self.buffer_copies.clear();
            self.image_copies.clear();
            self.new_images.clear();
            self.done_images.clear();
            self.ready.push(Err(e));
        }
    }

    fn fill(
        &mut self,
        ctx: &VkContext,
        allocator: &mut GpuAllocator,
        resources: &ResourceStore,
        slot: usize,
    ) -> Result<(), AngineError> {
        let Job { data, base, at } = self.job.as_mut().expect("the caller checked");
        let start = slot * self.limit;
        let mut used = 0;
        let put = |used: &mut usize, bytes: &[u8]| {
            // SAFETY: the buffer is mapped with `limit` bytes per slot, the callers below stay within, and the GPU
            // is done with `slot`.
            unsafe {
                let to = self.staging.memory.mapped.add(start + *used);
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            }
            let offset = (start + *used) as u64;
            *used = (*used + bytes.len()).next_multiple_of(BLOCK);
            offset
        };
        let targets = [resources.vertex_buf.raw, resources.index_buf.raw, resources.skin_buf.raw];
        for (i, bytes) in [&data.vertices, &data.indices, &data.skin].into_iter().enumerate() {
            let done = &mut at.buffers[i];
            let size = (bytes.len() - *done).min(self.limit - used);
            if size > 0 {
                let src_offset = put(&mut used, &bytes[*done..*done + size]);
                let dst_offset = base[i] + *done as u64;
                self.buffer_copies.push((targets[i], vk::BufferCopy { src_offset, dst_offset, size: size as u64 }));
                *done += size;
            }
        }
        while at.image < data.images.len() && used < self.limit && self.image_copies.len() < COPIES {
            let plan = &data.images[at.image];
            if self.images.len() == at.image {
                if !self.new_images.is_empty() {
                    // Making an image can take the driver a while: one per frame.
                    break;
                }
                let desc = ImageDesc {
                    layers: plan.layers.len() as u32,
                    mips: plan.mips,
                    view_type: plan.view,
                    ..sampled("level image", plan.width, plan.height, plan.format)
                };
                let image = allocator.create_image(&ctx.device, &desc)?;
                self.new_images.push(image_barrier(
                    image.raw,
                    color_range(image.mips, image.layers),
                    (vk::PipelineStageFlags2::NONE, vk::AccessFlags2::NONE),
                    (vk::PipelineStageFlags2::COPY, vk::AccessFlags2::TRANSFER_WRITE),
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                ));
                self.images.push(image);
            }
            let image = &self.images[at.image];
            let (w, h) = ((plan.width >> at.mip).max(1), (plan.height >> at.mip).max(1));
            let (side, bytes) = plan.block;
            let (rows, row_bytes) = (h.div_ceil(side), (w.div_ceil(side) * bytes) as usize);
            let fit = ((self.limit - used) / row_bytes).min((rows - at.row) as usize) as u32;
            if fit == 0 {
                break;
            }
            let from = plan.layers[at.layer] + at.offset + at.row as usize * row_bytes;
            let buffer_offset = put(&mut used, &data.texels[from..from + fit as usize * row_bytes]);
            let y = at.row * side;
            let region = vk::BufferImageCopy::default()
                .buffer_offset(buffer_offset)
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: at.mip,
                    base_array_layer: at.layer as u32,
                    layer_count: 1,
                })
                .image_offset(vk::Offset3D { x: 0, y: y as i32, z: 0 })
                .image_extent(vk::Extent3D { width: w, height: (fit * side).min(h - y), depth: 1 });
            self.image_copies.push((image.raw, region));
            at.row += fit;
            if at.row == rows {
                (at.row, at.mip, at.offset) = (0, at.mip + 1, at.offset + rows as usize * row_bytes);
            }
            if at.mip == plan.mips {
                (at.mip, at.offset, at.layer) = (0, 0, at.layer + 1);
            }
            if at.layer == plan.layers.len() {
                self.done_images.push(image_barrier(
                    image.raw,
                    color_range(image.mips, image.layers),
                    (vk::PipelineStageFlags2::COPY, vk::AccessFlags2::TRANSFER_WRITE),
                    (vk::PipelineStageFlags2::FRAGMENT_SHADER, vk::AccessFlags2::SHADER_SAMPLED_READ),
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                ));
                (at.layer, at.image) = (0, at.image + 1);
            }
        }
        Ok(())
    }

    /// Copies of this frame, outside a render pass and before all of them.
    pub fn record(&self, device: &Device, cmd: vk::CommandBuffer) {
        if self.buffer_copies.is_empty() && self.image_copies.is_empty() && self.new_images.is_empty() {
            return;
        }
        let visible = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COPY)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .dst_access_mask(vk::AccessFlags2::MEMORY_READ)];
        // SAFETY: `cmd` is recording outside a render pass; nothing on the GPU reads the targets yet, `fill` kept
        // all regions inside them, and the staging part belongs to this slot.
        unsafe {
            let before = vk::DependencyInfo::default().image_memory_barriers(&self.new_images);
            device.cmd_pipeline_barrier2(cmd, &before);
            for (to, copy) in &self.buffer_copies {
                device.cmd_copy_buffer(cmd, self.staging.raw, *to, std::slice::from_ref(copy));
            }
            for (to, region) in &self.image_copies {
                let layout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
                device.cmd_copy_buffer_to_image(cmd, self.staging.raw, *to, layout, std::slice::from_ref(region));
            }
            let after =
                vk::DependencyInfo::default().memory_barriers(&visible).image_memory_barriers(&self.done_images);
            device.cmd_pipeline_barrier2(cmd, &after);
        }
    }

    /// The device must be idle. Levels that were handed out are freed with the other resources.
    pub fn destroy(&mut self, device: &Device, allocator: &mut GpuAllocator) {
        let retired = self.retired_images.iter().map(|r| &r.1);
        self.images.iter().chain(retired).for_each(|i| allocator.destroy_image(device, i));
        allocator.destroy_buffer(device, &self.staging);
    }
}

/// Finds room for the geometry and checks that everything else will fit.
fn start(ctx: &VkContext, resources: &mut ResourceStore, mut data: Box<Prepared>) -> Result<Job, AngineError> {
    if data.arrays > 0 && !ctx.block_textures {
        let what = "level textures";
        return Err(AngineError::new(error::INVALID_TEXTURE_DATA, what, "BC data", "a GPU with BC textures"));
    }
    let max_layers = ctx.phys_props.limits.max_image_array_layers;
    if let Some(a) = data.images.iter().find(|a| a.layers.len() > max_layers as usize) {
        let what = format!("{} textures of {}x{}", a.layers.len(), a.width, a.height);
        return Err(AngineError::new(error::INVALID_TEXTURE_DATA, "level textures", what, max_layers.to_string()));
    }
    if data.light.is_some() {
        resources.check_light_room(data.images.len() - data.arrays - 3)?;
    }
    resources.check_room(data.arrays, data.level.package.materials.len() + 1)?;
    resources.reserve(&mut data.meshes)?;
    let base = data.meshes.first().map_or([0; 3], |m| {
        // The first skinned mesh has the first place of all skin vertices.
        let skin = data.meshes.iter().find_map(|m| m.skin.as_ref()).map_or(0, |s| s.first);
        [
            u64::from(m.first_vertex) * size_of::<Vertex>() as u64,
            u64::from(m.first_index) * 4,
            u64::from(skin) * size_of::<SkinVertex>() as u64,
        ]
    });
    Ok(Job { data, base, at: Cursor::default() })
}

/// Makes the uploaded data known to the renderer.
fn finish(
    ctx: &VkContext,
    allocator: &mut GpuAllocator,
    resources: &mut ResourceStore,
    data: Prepared,
    images: &mut Vec<GpuImage>,
) -> Result<Level, AngineError> {
    let Prepared { meshes, arrays, places, light, baked, mut level, .. } = data;
    level.textures.extend(images.drain(..arrays).map(|image| resources.add_texture(image)));
    if let Some((zones, pages, layers)) = light {
        let mut next = || images.remove(0);
        let lightmap = Lightmap { color: next(), direction: Some(next()), pages, layers };
        let lightmap = resources.lightmaps.spawn(lightmap).expect("`start` checked the room");
        let sky = resources.skies.spawn(SkyTexture(next())).expect("`start` checked the room");
        let cubes = images.drain(..).map(|i| resources.cubemaps.spawn(Cubemap(i)).expect("`start` checked the room"));
        level.light = Some(zones.finish(lightmap, sky, cubes));
    }
    level.meshes.extend(meshes.into_iter().map(|m| resources.add_mesh(m)));
    let texture = |i: u32| {
        let &(array, layer) = places.get(i as usize)?;
        Some(Texture { array: level.textures[array as usize], layer })
    };
    let plain = [MaterialDesc::default()];
    for desc in level.package.materials.iter().map(|m| material(m, &texture)).chain(plain) {
        match resources.create_material(&desc) {
            Ok(handle) => level.materials.push(handle),
            Err(e) => {
                let _ = ctx.wait_idle();
                free(ctx, allocator, resources, &level);
                return Err(e);
            }
        }
    }
    for (i, baked) in level.package.instances.iter().zip(baked) {
        let mesh = &level.package.meshes[i.mesh as usize];
        // The plain material is the last one.
        let material = level.materials[(mesh.material as usize).min(level.materials.len() - 1)];
        let place = match level.skins.get(mesh.skin as usize) {
            Some(skin) => skin.root,
            None => Mat4::from_cols_array(&i.transform),
        };
        let item = DrawItem::new(level.meshes[i.mesh as usize], material, place);
        level.items.push(DrawItem { baked, ..item });
    }
    Ok(level)
}

fn material(m: &MaterialRec, texture: &impl Fn(u32) -> Option<Texture>) -> MaterialDesc {
    let [r, g, b, _] = m.base_color;
    // Matte metal without a mirror image would only be black.
    let shiny = m.roughness < 0.5 || m.metallic > 0.0 && m.roughness < 1.0;
    MaterialDesc {
        texture: texture(m.base),
        base_color: [r, g, b],
        alpha_cutoff: (m.flags & 2 != 0).then_some(m.alpha_cutoff),
        double_sided: m.flags & 1 != 0,
        opacity: (m.flags & 8 != 0).then_some(m.base_color[3]),
        unlit: m.flags & 4 != 0,
        emissive: m.emissive,
        emissive_texture: texture(m.emissive_map),
        normal_map: texture(m.normal).map(|texture| NormalMap { texture, strength: 1.0 }),
        reflective: shiny.then_some(Reflective { metallic: m.metallic, roughness: m.roughness }),
        ..MaterialDesc::default()
    }
}

/// The GPU must be done with the level.
fn free(ctx: &VkContext, allocator: &mut GpuAllocator, resources: &mut ResourceStore, level: &Level) {
    level.materials.iter().for_each(|&m| resources.remove_material(m));
    level.meshes.iter().for_each(|&m| resources.remove_mesh(m));
    level.textures.iter().for_each(|&t| resources.remove_texture(ctx, allocator, t));
    // Empty for a level that was given back: its images are waited for by themselves.
    if let Some(light) = &level.light {
        light.take_images(resources).for_each(|image| allocator.destroy_image(&ctx.device, &image));
    }
}
