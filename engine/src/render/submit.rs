//! Camera, draw list, and the per-frame batcher: cull, pick lights, sort, instance. Nothing here
//! allocates per frame.

use ash::{Device, vk};
use glam::camera::rh::{proj::vulkan::perspective, view::look_at_mat4};
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use serde::Serialize;

use crate::anim::{MAX_BONES, Palette, SkinMatrix};
use crate::core::error::{self, EngineError};
use crate::render::FRAMES_IN_FLIGHT;
use crate::render::alloc::{GpuAllocator, GpuBuffer, MemoryKind};
use crate::render::light::{Environment, Probe, Reach, ShadowView, pick_lights};
use crate::render::material::Material;
use crate::render::mirror::MirrorView;
use crate::render::resource::{MaterialHandle, Mesh, MeshHandle, ResourceStore};

/// Right-handed, Y up, looks down -Z by default. Distances in meters, angles in radians.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub(crate) view_proj: Mat4,
    pub(crate) eye: Vec3,
    pub(crate) forward: Vec3,
    /// From the image center to its right and bottom edge, at distance 1.
    pub(crate) ray_right: Vec3,
    pub(crate) ray_down: Vec3,
    aspect: f32,
    pub(crate) z_near: f32,
    z_far: f32,
    planes: [Vec4; 6],
    /// For `DrawItem::held`.
    pub(crate) held_view_proj: Mat4,
    held_planes: [Vec4; 6],
    held_fov: f32,
}

/// Part of the depth range that belongs to held items: they are in front of everything else.
pub(crate) const HELD_DEPTH: f32 = 0.02;
/// Nearest and farthest meters of held items.
const HELD_RANGE: (f32, f32) = (0.02, 5.0);

impl Camera {
    /// `target` must differ from `eye`, and `up` (unit length) must not be parallel to the view direction.
    pub fn perspective(
        eye: Vec3,
        target: Vec3,
        up: Vec3,
        fov_y_radians: f32,
        aspect: f32,
        z_near: f32,
        z_far: f32,
    ) -> Self {
        let view_proj = perspective(fov_y_radians, aspect, z_near, z_far) * look_at_mat4(eye, target, up);
        let forward = (target - eye).normalize();
        let right = forward.cross(up).normalize();
        let half_height = (fov_y_radians * 0.5).tan();
        let ray_down = forward.cross(right) * half_height;
        let ray_right = right * half_height * aspect;
        let planes = frustum_planes(&view_proj);
        let (held_view_proj, held_planes) = (view_proj, planes);
        Self {
            view_proj,
            eye,
            forward,
            ray_right,
            ray_down,
            aspect,
            z_near,
            z_far,
            planes,
            held_view_proj,
            held_planes,
            held_fov: fov_y_radians,
        }
        .with_held_fov(fov_y_radians)
    }

    /// Field of view of held items (`DrawItem::held`). It is that of the scene at first; a fixed smaller one
    /// keeps hands in shape when the player picks a wide view.
    pub fn with_held_fov(mut self, fov_y_radians: f32) -> Self {
        let (near, far) = HELD_RANGE;
        let view = look_at_mat4(self.eye, self.eye + self.forward, -self.ray_down.normalize());
        self.held_view_proj = perspective(fov_y_radians, self.aspect, near, far) * view;
        self.held_planes = frustum_planes(&self.held_view_proj);
        self.held_fov = fov_y_radians;
        self
    }

    /// The same view for an image of another shape.
    pub(crate) fn with_aspect(&self, aspect: f32) -> Self {
        if (self.aspect - aspect).abs() < 1e-5 {
            return *self;
        }
        let (up, fov) = (-self.ray_down.normalize(), 2.0 * self.ray_down.length().atan());
        Self::perspective(self.eye, self.eye + self.forward, up, fov, aspect, self.z_near, self.z_far)
            .with_held_fov(self.held_fov)
    }

    /// The mirror image of this camera, looking at the scene itself: what it sees at a place on screen is what this
    /// camera sees there in a mirror in `plane` (unit normal).
    pub(crate) fn mirrored(&self, plane: Vec4) -> Self {
        let n = plane.truncate();
        let turn = |v: Vec3| v - n * (2.0 * v.dot(n));
        let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| turn(a).extend(0.0));
        let mirror = Mat4::from_cols(x, y, z, (n * (-2.0 * plane.w)).extend(1.0));
        Self {
            view_proj: self.view_proj * mirror,
            eye: mirror.transform_point3(self.eye),
            forward: turn(self.forward),
            ray_right: turn(self.ray_right),
            ray_down: turn(self.ray_down),
            ..*self
        }
    }

    /// `Frame::depth` in shaders/common.glsl.
    pub(crate) fn depth_to_meters(&self) -> [f32; 4] {
        let scale = (self.z_far - self.z_near) / (1.0 - HELD_DEPTH);
        [self.z_near * self.z_far, self.z_far, scale, HELD_DEPTH]
    }

    /// Internal pixels that one meter covers at a distance of one meter.
    fn pixels_per_radian(&self, internal_height: u32) -> f32 {
        internal_height as f32 * 0.5 / self.ray_down.length()
    }

    pub fn sphere_visible(&self, center: Vec3, radius: f32) -> bool {
        sphere_inside(&self.planes, center, radius)
    }

    /// View depth scaled to 0..=65535, near to far.
    fn depth_key(&self, p: Vec3) -> u16 {
        // A float to int cast saturates, so points behind the camera become 0.
        ((p - self.eye).dot(self.forward) / self.z_far * 65535.0) as u16
    }
}

/// Planes of a view volume, normals inwards. Gribb-Hartmann for Vulkan clip space: -w <= x,y <= w and
/// 0 <= z <= w.
pub(crate) fn frustum_planes(view_proj: &Mat4) -> [Vec4; 6] {
    let [x, y, z, w] = [0, 1, 2, 3].map(|i| view_proj.row(i));
    [w + x, w - x, w + y, w - y, z, w - z].map(|p| p / p.truncate().length())
}

pub(crate) fn sphere_inside(planes: &[Vec4], center: Vec3, radius: f32) -> bool {
    planes.iter().all(|p| p.dot(center.extend(1.0)) >= -radius)
}

/// Where the baked light of an item comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Baked {
    /// `Environment::ambient_sky` and `ambient_ground`.
    #[default]
    None,
    /// For moving objects: `ProbeGrid::sample` at their position.
    Probe(Probe),
    /// For static objects: page of `Environment::lightmap`, read at `uv2 * scale + offset`.
    /// Both lie in 0..=1.
    Lightmap { page: u32, scale: Vec2, offset: Vec2 },
}

#[derive(Clone, Copy, Debug)]
pub struct DrawItem {
    pub mesh: MeshHandle,
    pub material: MaterialHandle,
    /// Affine: translation, rotation, scale. Negative scale mirrors the mesh. Shear can make the
    /// culling sphere too small.
    pub transform: Mat4,
    pub baked: Baked,
    /// Appears in the shadow map of `Environment::shadow`. Leave off for the ground and other large
    /// static objects whose shadow is in the lightmap.
    pub casts_shadow: bool,
    /// Bends a skinned mesh; from `DrawList::push_pose` of the same frame.
    pub pose: Option<PoseId>,
    /// First-person hands and what they hold: drawn over the whole scene, so never inside a wall, with the
    /// field of view of `Camera::with_held_fov`. `transform` stays in world space, and light and received
    /// shadows are those of that place. Never casts a shadow.
    pub held: bool,
    /// Whether mirrors show it (`MaterialDesc::mirror`). They never show held items, blob shadows, particles, bloom
    /// and themselves.
    pub in_mirrors: InMirrors,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InMirrors {
    #[default]
    Yes,
    /// Saves its triangles.
    No,
    /// Not drawn outside of mirrors: the body of a first-person player.
    Only,
}

/// Position in the poses of a `DrawList`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoseId(u8);

/// Animated characters per frame: every NPC (`npc::MAX_NPCS`), the hands, and some of the game's own.
pub const MAX_POSES: usize = 24;

impl DrawItem {
    /// Ambient light only, no shadow.
    pub fn new(mesh: MeshHandle, material: MaterialHandle, transform: Mat4) -> Self {
        Self {
            mesh,
            material,
            transform,
            baked: Baked::None,
            casts_shadow: false,
            pose: None,
            held: false,
            in_mirrors: InMirrors::Yes,
        }
    }

    /// Drawn outside of mirrors.
    pub(crate) fn seen(&self) -> bool {
        self.in_mirrors != InMirrors::Only
    }
}

/// Soft dark spot on the ground: a cheap shadow for a moving object.
#[derive(Clone, Copy, Debug)]
pub struct BlobShadow {
    /// On the ground below the object.
    pub position: Vec3,
    /// Ground normal, unit length.
    pub normal: Vec3,
    pub radius: f32,
    /// Darkness of the center, 0..=1.
    pub strength: f32,
}

/// Fixed-capacity list the caller refills every frame.
pub struct DrawList {
    items: Vec<DrawItem>,
    blobs: Vec<BlobShadow>,
    /// Bones of all poses one after the other, and how many each has.
    bones: Vec<SkinMatrix>,
    poses: [(u16, u16); MAX_POSES],
    pose_count: usize,
    capacity: usize,
}

impl DrawList {
    /// Room for `capacity` items and as many blob shadows.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            items: Vec::with_capacity(capacity),
            blobs: Vec::with_capacity(capacity),
            bones: Vec::with_capacity(MAX_POSES * MAX_BONES),
            poses: [(0, 0); MAX_POSES],
            pose_count: 0,
            capacity,
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.blobs.clear();
        self.bones.clear();
        self.pose_count = 0;
    }

    pub(crate) fn items(&self) -> &[DrawItem] {
        &self.items
    }

    /// Items, without blob shadows.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.blobs.is_empty()
    }

    /// E0404 when the list is full; it never grows.
    pub fn push(&mut self, item: DrawItem) -> Result<(), EngineError> {
        push_within(&mut self.items, item, self.capacity)
    }

    /// Takes the bones of one character. Give the result to all items that belong to it. E0404 after
    /// `MAX_POSES`.
    pub fn push_pose(&mut self, palette: &Palette) -> Result<PoseId, EngineError> {
        if self.pose_count == MAX_POSES {
            let n = MAX_POSES.to_string();
            return Err(EngineError::new(error::RESOURCE_POOL_FULL, "poses", format!("{n} + 1"), n));
        }
        let id = self.pose_count;
        self.poses[id] = (self.bones.len() as u16, palette.rows().len() as u16);
        self.bones.extend_from_slice(palette.rows());
        self.pose_count += 1;
        Ok(PoseId(id as u8))
    }

    /// First bone of a pose, and its bones.
    fn pose(&self, id: PoseId) -> Option<(u32, &[SkinMatrix])> {
        let (first, count) = *self.poses[..self.pose_count].get(usize::from(id.0))?;
        Some((first.into(), &self.bones[usize::from(first)..][..usize::from(count)]))
    }

    /// E0404 when the list is full; it never grows.
    pub fn push_blob(&mut self, blob: BlobShadow) -> Result<(), EngineError> {
        push_within(&mut self.blobs, blob, self.capacity)
    }
}

fn push_within<T>(list: &mut Vec<T>, value: T, capacity: usize) -> Result<(), EngineError> {
    if list.len() == capacity {
        let n = capacity.to_string();
        return Err(EngineError::new(error::RESOURCE_POOL_FULL, "draw list", format!("{n} + 1"), n));
    }
    list.push(value);
    Ok(())
}

/// `submitted = instances + culled + rejected`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FrameStats {
    pub submitted: u32,
    pub culled: u32,
    /// Not drawn: stale handle, a skinned mesh whose pose has too few bones, a pose of another frame, or more
    /// visible items than `RenderConfig::max_instances`.
    pub rejected: u32,
    pub instances: u32,
    pub draw_calls: u32,
    pub triangles: u64,
    /// Items and draw calls in the shadow map. 0 = the shadow pass did not run.
    pub shadow_casters: u32,
    pub shadow_draw_calls: u32,
    pub blobs: u32,
    /// Instances drawn with their coarse detail level.
    pub low_detail: u32,
    pub poses: u32,
    pub particles: u32,
    /// Instances with an opacity, contained in `instances`.
    pub glass: u32,
    /// The picture in the mirrors. 0 = its pass did not run. Not contained in the counts above.
    pub mirror_instances: u32,
    pub mirror_draw_calls: u32,
    pub mirror_triangles: u64,
}

/// `Instance` in shaders/common.glsl, std430.
#[repr(C)]
#[derive(Clone, Copy)]
struct GpuInstance {
    /// Rows of the 3x4 world matrix.
    rows: [[f32; 4]; 3],
    material: u32,
    /// 0 = ambient, 1 = probe, 2 + n = lightmap page n.
    baked: u32,
    light_index: u32,
    light_weight: u32,
    /// Probe, or lightmap scale and offset.
    probe: [u32; 6],
    /// Bit 0 = held, the rest = 1 + first bone, or 0.
    pose: u32,
    skin_offset: i32,
}
const _: () = assert!(size_of::<GpuInstance>() == 96);

#[derive(Clone, Copy)]
struct Entry {
    mesh: MeshHandle,
    material: MaterialHandle,
    instance: GpuInstance,
}

#[derive(Clone, Copy)]
pub(crate) struct Batch {
    order: u64,
    /// First entry of this batch in the sorted key list.
    start: u32,
    /// Position in the forward pipelines, or 1 for alpha test in the shadow pass.
    pub pipeline: u8,
    pub held: bool,
    pub double_sided: bool,
    pub mirrored: bool,
    pub index_count: u32,
    pub first_index: u32,
    pub vertex_offset: i32,
    pub first_instance: u32,
    pub instance_count: u32,
    /// For glass: meters along the view direction, and how many particles are farther away.
    pub depth: f32,
    pub particles_before: u32,
}

/// Entries, their sort keys, and the batches made from them.
pub(crate) struct Pass {
    entries: Vec<Entry>,
    /// (sort key, index into `entries`).
    keys: Vec<(u64, u32)>,
    pub batches: Vec<Batch>,
    max: usize,
}

impl Pass {
    fn new(max: usize) -> Self {
        Self { entries: Vec::with_capacity(max), keys: Vec::with_capacity(max), batches: Vec::with_capacity(max), max }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.keys.clear();
        self.batches.clear();
    }

    /// `false` when full. `state` = not held << 7 | pipeline << 3 | coarse << 2 | double sided << 1 | mirrored.
    fn add(&mut self, state: u8, mesh: &Mesh, material: &Material, depth: u16, entry: Entry) -> bool {
        if self.entries.len() == self.max {
            return false;
        }
        let key = u64::from(state) << 48
            | u64::from(mesh.sort_id) << 32
            | u64::from(material.slot & 0xFFFF) << 16
            | u64::from(depth);
        self.keys.push((key, self.entries.len() as u32));
        self.entries.push(entry);
        true
    }

    /// Equal state + mesh + material become one instanced draw. Batches are ordered by state, then by their
    /// nearest instance, front to back. Writes the instances to `out` and returns the triangle count.
    fn finish(&mut self, resources: &ResourceStore, out: &mut [GpuInstance], first_instance: usize) -> u64 {
        // In-place sorts, no allocation.
        self.keys.sort_unstable();
        let (mut start, mut triangles) = (0, 0);
        while start < self.keys.len() {
            let (key, first) = self.keys[start];
            let head = self.entries[first as usize];
            // Handles decide, not the whole key: mesh sort ids can repeat after 65536 creations.
            let same = |&(k, i): &(u64, u32)| {
                let e = &self.entries[i as usize];
                k >> 48 == key >> 48 && e.mesh == head.mesh && e.material == head.material
            };
            let count = self.keys[start..].iter().take_while(|k| same(k)).count();
            let batch = Batch {
                order: (key >> 48) << 48 | (key & 0xFFFF) << 32 | (key >> 16) & 0xFFFF_FFFF,
                start: start as u32,
                instance_count: count as u32,
                ..Batch::new((key >> 48) as u8, &head, resources)
            };
            self.batches.push(batch);
            triangles += u64::from(batch.index_count / 3) * count as u64;
            start += count;
        }
        self.batches.sort_unstable_by_key(|b| b.order);
        let mut next = first_instance;
        for b in &mut self.batches {
            b.first_instance = next as u32;
            for &(_, i) in &self.keys[b.start as usize..][..b.instance_count as usize] {
                out[next] = self.entries[i as usize].instance;
                next += 1;
            }
        }
        triangles
    }
}

impl Batch {
    /// One instance.
    fn new(state: u8, entry: &Entry, resources: &ResourceStore) -> Self {
        let (mesh, _) = resources.lookup(entry.mesh, entry.material).expect("looked up when added");
        // The coarse indices follow the full ones.
        let low = state & 4 != 0;
        Self {
            order: 0,
            start: 0,
            pipeline: state >> 3 & 15,
            held: state & 0x80 == 0,
            double_sided: state & 2 != 0,
            mirrored: state & 1 != 0,
            index_count: if low { mesh.low_count } else { mesh.index_count },
            first_index: mesh.first_index + if low { mesh.index_count } else { 0 },
            vertex_offset: mesh.first_vertex as i32,
            first_instance: 0,
            instance_count: 1,
            depth: 0.0,
            particles_before: 0,
        }
    }
}

/// Orders by view depth, far to near; for non-negative `depth`.
pub(crate) fn far_first(depth: f32) -> u32 {
    !depth.max(0.0).to_bits()
}

pub(crate) struct Batcher {
    max_instances: usize,
    forward: Pass,
    /// One batch per visible glass item, far to near, held ones last.
    pub glass: Vec<Batch>,
    glass_entries: Vec<Entry>,
    shadow: Pass,
    /// What the mirror shows.
    pub mirror: Pass,
    pub mirror_glass: Vec<Batch>,
    mirror_glass_entries: Vec<Entry>,
    /// First instance and number of blob shadows.
    pub blobs: (u32, u32),
    /// Per slot `max_instances` each for the forward pass, the shadow pass, blobs and, with mirrors, the mirror pass.
    /// Always mapped.
    pub ring: GpuBuffer,
    pub stride: u64,
    /// Bones of `MAX_POSES` poses per slot, always mapped.
    pub bones: GpuBuffer,
    /// Where the eye was when detail levels were last chosen.
    lod_eye: Vec3,
    /// Set before `prepare`.
    pub lod: Lod,
}

/// The eye moves this far before detail levels are chosen again, so that a swaying head at the limit does not make
/// objects flicker.
const LOD_STEP: f32 = 0.25;

impl Batcher {
    pub fn new(
        device: &Device,
        allocator: &mut GpuAllocator,
        max_instances: usize,
        mirrors: bool,
    ) -> Result<Self, EngineError> {
        let mirrored = if mirrors { max_instances } else { 0 };
        // 256 is the largest storage buffer offset alignment Vulkan allows a driver to ask for.
        let stride = (((3 * max_instances + mirrored) * size_of::<GpuInstance>()) as u64).next_multiple_of(256);
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let bytes = stride * FRAMES_IN_FLIGHT as u64;
        Ok(Self {
            max_instances,
            forward: Pass::new(max_instances),
            glass: Vec::with_capacity(max_instances),
            glass_entries: Vec::with_capacity(max_instances),
            shadow: Pass::new(max_instances),
            mirror: Pass::new(mirrored),
            mirror_glass: Vec::with_capacity(mirrored),
            mirror_glass_entries: Vec::with_capacity(mirrored),
            blobs: (0, 0),
            ring: allocator.create_buffer(device, bytes, usage, MemoryKind::Upload, "instance ring")?,
            stride,
            bones: allocator.create_buffer(
                device,
                (FRAMES_IN_FLIGHT * MAX_POSES * MAX_BONES * size_of::<SkinMatrix>()) as u64,
                usage,
                MemoryKind::Upload,
                "bone ring",
            )?,
            lod_eye: Vec3::INFINITY,
            lod: Lod { pixels: 0.0, mirror_pixels: 0.0, internal_height: 1 },
        })
    }

    pub fn forward(&self) -> &[Batch] {
        &self.forward.batches
    }

    pub fn shadow(&self) -> &[Batch] {
        &self.shadow.batches
    }

    /// Builds this frame's batches and writes the instances of `slot`, whose fence must have been waited on.
    pub fn prepare(
        &mut self,
        slot: usize,
        views: &Views<'_>,
        env: &Environment,
        list: &DrawList,
        resources: &ResourceStore,
    ) -> FrameStats {
        let Views { camera, shadow, mirror } = *views;
        self.forward.clear();
        self.shadow.clear();
        self.mirror.clear();
        self.mirror_glass.clear();
        self.mirror_glass_entries.clear();
        self.glass.clear();
        self.glass_entries.clear();
        let mut stats =
            FrameStats { submitted: list.len() as u32, poses: list.pose_count as u32, ..FrameStats::default() };
        // SAFETY: the buffer is mapped, holds `MAX_POSES * MAX_BONES` matrices per slot, which is what fits into
        // a list, and the GPU is done with `slot`.
        unsafe {
            let first = self.bones.memory.mapped.cast::<SkinMatrix>().add(slot * MAX_POSES * MAX_BONES);
            std::ptr::copy_nonoverlapping(list.bones.as_ptr(), first, list.bones.len());
        }
        if self.lod_eye.distance(camera.eye) >= LOD_STEP {
            self.lod_eye = camera.eye;
        }
        // The coarse level is for diameter / distance below this.
        let low_below = self.lod.pixels / camera.pixels_per_radian(self.lod.internal_height);
        let mirror_low_below = self.lod.mirror_pixels / camera.pixels_per_radian(self.lod.internal_height);
        let mirror_lod_eye = mirror.map_or(Vec3::ZERO, |m| m.image(self.lod_eye));

        for item in &list.items {
            let Some((mesh, material)) = resources.lookup(item.mesh, item.material) else {
                stats.rejected += 1;
                continue;
            };
            let m = &item.transform;
            let mut shape = (mesh.sphere_center, mesh.sphere_radius, mesh.box_min, mesh.box_max);
            let mut pose = 0;
            if let Some(id) = item.pose {
                let posed = list.pose(id).and_then(|(first, bones)| Some((first, animated_box(mesh, bones)?)));
                let Some((first, (min, max))) = posed else {
                    stats.rejected += 1;
                    continue;
                };
                pose = (first + 1) << 1;
                shape = ((min + max) * 0.5, (max - min).length() * 0.5, min, max);
            }
            let (sphere_center, sphere_radius, box_min, box_max) = shape;
            let center = m.transform_point3(sphere_center);
            let scale_squared = [m.x_axis, m.y_axis, m.z_axis].map(|a| a.truncate().length_squared());
            let scale = scale_squared.into_iter().fold(0.0, f32::max).sqrt();
            let radius = sphere_radius * scale * material.grow;
            let planes = if item.held { &camera.held_planes } else { &camera.planes };
            let visible = item.seen() && sphere_inside(planes, center, radius);
            let mirrored_in = mirror.filter(|v| {
                !item.held
                    && item.in_mirrors != InMirrors::No
                    && v.sees(center, radius)
                    // The mirror itself, and the ground around a lake. A custom shader can move vertices out of the box.
                    && (material.grow > 1.0 || v.in_front(m, box_min, box_max))
            });
            // Glass lets the light through.
            let casts =
                item.casts_shadow && !item.held && !material.glass && shadow.is_some_and(|s| s.sees(center, radius));
            if !visible {
                stats.culled += 1;
            }
            if !visible && !casts && mirrored_in.is_none() {
                continue;
            }

            let (baked, probe) = match item.baked {
                Baked::None => (0, [0; 6]),
                Baked::Probe(p) => (1, p),
                Baked::Lightmap { page, scale, offset } => {
                    let pack = |v: Vec2| {
                        let [x, y] = v.to_array().map(|v| (v.clamp(0.0, 1.0) * 65535.0).round() as u32);
                        x | y << 16
                    };
                    (page.saturating_add(2), [pack(scale), pack(offset), 0, 0, 0, 0])
                }
            };
            let lit = (visible || mirrored_in.is_some()) && !material.unlit;
            let (light_index, light_weight) = if lit && env.lights.iter().any(Option::is_some) {
                let reach = Reach {
                    center,
                    radius,
                    to_object: m.inverse(),
                    box_min,
                    box_max,
                    min_scale: scale_squared.into_iter().fold(f32::MAX, f32::min).sqrt(),
                    margin: sphere_radius * scale * (material.grow - 1.0),
                };
                pick_lights(&env.lights, &reach)
            } else {
                (0, 0)
            };
            let entry = Entry {
                mesh: item.mesh,
                material: item.material,
                instance: GpuInstance {
                    rows: [0, 1, 2].map(|i| m.row(i).to_array()),
                    material: material.slot,
                    baked,
                    light_index,
                    light_weight,
                    probe,
                    pose: pose | u32::from(item.held),
                    skin_offset: mesh.skin.as_ref().map_or(0, |s| s.first as i32 - mesh.first_vertex as i32),
                },
            };
            // By distance, not by depth: turning the head changes nothing.
            let low = mesh.low_count > 0 && 2.0 * radius < low_below * center.distance(self.lod_eye);
            let mirrored = m.determinant() < 0.0;
            let state = |pipeline: u8, low: bool| {
                u8::from(!item.held) << 7
                    | pipeline << 3
                    | u8::from(low) << 2
                    | u8::from(material.double_sided) << 1
                    | u8::from(mirrored)
            };
            let depth = camera.depth_key(center);
            let full = self.forward.entries.len() + self.glass.len() == self.max_instances;
            if visible && material.glass && !full {
                let depth = (center - camera.eye).dot(camera.forward);
                let order = u64::from(item.held) << 32 | u64::from(far_first(depth));
                let start = self.glass_entries.len() as u32;
                self.glass.push(Batch { order, start, depth, ..Batch::new(state(0, low), &entry, resources) });
                self.glass_entries.push(entry);
            } else if visible {
                if !full && self.forward.add(state(material.pipeline, low), mesh, material, depth, entry) {
                    stats.low_detail += u32::from(low);
                } else {
                    stats.rejected += 1;
                }
            }
            if casts {
                // Order does not matter for a depth-only pass.
                self.shadow.add(state(u8::from(material.alpha_shadow), low), mesh, material, 0, entry);
            }
            if let Some(m) = mirrored_in {
                let low = mesh.low_count > 0 && 2.0 * radius < mirror_low_below * center.distance(mirror_lod_eye);
                if self.mirror.entries.len() + self.mirror_glass.len() == self.max_instances {
                    stats.rejected += 1;
                } else if material.glass {
                    let depth = (center - m.camera.eye).dot(m.camera.forward);
                    let (order, start) = (u64::from(far_first(depth)), self.mirror_glass_entries.len() as u32);
                    let batch = Batch::new(state(0, low), &entry, resources);
                    self.mirror_glass.push(Batch { order, start, depth, ..batch });
                    self.mirror_glass_entries.push(entry);
                } else {
                    let depth = m.camera.depth_key(center);
                    self.mirror.add(state(material.pipeline, low), mesh, material, depth, entry);
                }
            }
        }

        let parts = if self.mirror.max > 0 { 4 } else { 3 };
        // SAFETY: the ring is mapped, holds `parts` * `max_instances` instances per slot, and the GPU is done with
        // `slot`. `GpuInstance` is plain floats and integers; slab and slot offsets are aligned beyond its 4 bytes.
        let out = unsafe {
            let first = self.ring.memory.mapped.add(slot * self.stride as usize).cast::<GpuInstance>();
            std::slice::from_raw_parts_mut(first, parts * self.max_instances)
        };
        stats.triangles = self.forward.finish(resources, out, 0);
        stats.triangles += finish_glass(&mut self.glass, &self.glass_entries, out, self.forward.entries.len());
        if mirror.is_some() {
            let first = 3 * self.max_instances;
            stats.mirror_triangles = self.mirror.finish(resources, out, first);
            let next = first + self.mirror.entries.len();
            stats.mirror_triangles += finish_glass(&mut self.mirror_glass, &self.mirror_glass_entries, out, next);
            let glass = self.mirror_glass.len();
            stats.mirror_instances = (self.mirror.entries.len() + glass) as u32;
            stats.mirror_draw_calls = (self.mirror.batches.len() + glass) as u32;
        }
        self.shadow.finish(resources, out, self.max_instances);

        let first_blob = 2 * self.max_instances;
        let mut blobs = 0;
        for b in &list.blobs {
            if blobs == self.max_instances || !camera.sphere_visible(b.position, b.radius) {
                continue;
            }
            // Slightly above the ground, so that it wins the depth test.
            let lift = b.position + b.normal * 0.015;
            let turn = Quat::from_rotation_arc(Vec3::Y, b.normal);
            let m = Mat4::from_scale_rotation_translation(Vec3::splat(b.radius), turn, lift);
            out[first_blob + blobs] = GpuInstance {
                rows: [0, 1, 2].map(|i| m.row(i).to_array()),
                material: 0,
                baked: 0,
                light_index: 0,
                light_weight: 0,
                probe: [b.strength.clamp(0.0, 1.0).to_bits(), 0, 0, 0, 0, 0],
                pose: 0,
                skin_offset: 0,
            };
            blobs += 1;
        }
        self.blobs = (first_blob as u32, blobs as u32);

        stats.glass = self.glass.len() as u32;
        stats.instances = self.forward.entries.len() as u32 + stats.glass;
        stats.draw_calls = self.forward.batches.len() as u32 + stats.glass;
        stats.shadow_casters = self.shadow.entries.len() as u32;
        stats.shadow_draw_calls = self.shadow.batches.len() as u32;
        stats.blobs = blobs as u32;
        stats
    }
}

/// Sorts far to near, writes the instances from `first` on, and returns the triangle count.
fn finish_glass(glass: &mut [Batch], entries: &[Entry], out: &mut [GpuInstance], first: usize) -> u64 {
    glass.sort_unstable_by_key(|b| (b.order, b.start));
    let mut triangles = 0;
    for (i, b) in glass.iter_mut().enumerate() {
        b.first_instance = (first + i) as u32;
        out[first + i] = entries[b.start as usize].instance;
        triangles += u64::from(b.index_count / 3);
    }
    triangles
}

/// From where the scene is drawn.
#[derive(Clone, Copy)]
pub(crate) struct Views<'a> {
    pub camera: &'a Camera,
    pub shadow: Option<&'a ShadowView>,
    pub mirror: Option<&'a MirrorView>,
}

/// When to use the coarse detail level.
#[derive(Clone, Copy)]
pub(crate) struct Lod {
    /// Below this diameter on screen.
    pub pixels: f32,
    /// The same in the mirror.
    pub mirror_pixels: f32,
    pub internal_height: u32,
}

/// Box around a skinned mesh in a pose: a vertex lies between its places in the boxes of its bones. `None` when
/// the mesh is rigid or needs more bones than there are.
fn animated_box(mesh: &Mesh, bones: &[SkinMatrix]) -> Option<(Vec3, Vec3)> {
    let boxes = &mesh.skin.as_ref()?.boxes;
    if boxes.len() > bones.len() {
        return None;
    }
    let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for (b, rows) in boxes.iter().zip(bones) {
        let Some((min, max)) = b else { continue };
        let rows = rows.map(Vec4::from);
        let (center, half) = ((*min + *max) * 0.5, (*max - *min) * 0.5);
        let center = Vec3::from(rows.map(|r| r.dot(center.extend(1.0))));
        let half = Vec3::from(rows.map(|r| r.truncate().abs().dot(half)));
        (low, high) = (low.min(center - half), high.max(center + half));
    }
    Some((low, high))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> Camera {
        Camera::perspective(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y, 60f32.to_radians(), 16.0 / 9.0, 0.5, 50.0)
    }

    #[test]
    fn sphere_culling_on_every_plane() {
        let cam = camera();
        let sees = |x, y, z, r| cam.sphere_visible(Vec3::new(x, y, z), r);
        assert!(sees(0.0, 0.0, -5.0, 0.5));
        assert!(!sees(0.0, 0.0, 2.0, 0.5), "behind");
        assert!(!sees(0.0, 0.0, -60.0, 1.0), "past far");
        assert!(sees(0.0, 0.0, -50.8, 1.0), "straddles far");
        // Half height at z = -5 is 2.887, half width 5.132.
        for s in [-1.0, 1.0] {
            assert!(!sees(s * 7.0, 0.0, -5.0, 0.5), "beside");
            assert!(sees(s * 5.3, 0.0, -5.0, 0.5), "straddles side");
            assert!(!sees(0.0, s * 4.5, -5.0, 0.5), "above or below");
            assert!(sees(0.0, s * 3.1, -5.0, 0.5), "straddles top or bottom");
        }
    }

    #[test]
    fn projection_is_vulkan_y_down_and_zero_to_one() {
        let cam = camera();
        assert!(cam.view_proj.project_point3(Vec3::new(0.0, 1.0, -5.0)).y < 0.0);
        assert!(cam.view_proj.project_point3(Vec3::new(0.0, 0.0, -0.5)).z.abs() < 1e-5);
        assert!((cam.view_proj.project_point3(Vec3::new(0.0, 0.0, -50.0)).z - 1.0).abs() < 1e-5);
        assert_eq!((cam.depth_key(Vec3::Z), cam.depth_key(Vec3::new(0.0, 0.0, -99.0))), (0, 65535));
    }
}
