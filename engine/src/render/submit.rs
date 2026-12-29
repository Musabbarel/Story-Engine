//! Camera, draw list, and the per-frame batcher: cull, sort, instance. Nothing here allocates per frame.

use ash::{Device, vk};
use glam::camera::rh::{proj::vulkan::perspective, view::look_at_mat4};
use glam::{Mat4, Vec3, Vec4};
use serde::Serialize;

use crate::core::error::{self, AngineError};
use crate::render::FRAMES_IN_FLIGHT;
use crate::render::alloc::{GpuAllocator, GpuBuffer, MemoryKind};
use crate::render::resource::{MaterialHandle, MeshHandle, ResourceStore};

/// Right-handed, Y up, looks down -Z by default. Distances in meters, angles in radians.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub(crate) view_proj: Mat4,
    eye: Vec3,
    forward: Vec3,
    z_far: f32,
    /// Normals point inwards.
    planes: [Vec4; 6],
}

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
        // Gribb-Hartmann for Vulkan clip space: -w <= x,y <= w and 0 <= z <= w.
        let [x, y, z, w] = [0, 1, 2, 3].map(|i| view_proj.row(i));
        let planes = [w + x, w - x, w + y, w - y, z, w - z].map(|p| p / p.truncate().length());
        Self { view_proj, eye, forward: (target - eye).normalize(), z_far, planes }
    }

    pub fn sphere_visible(&self, center: Vec3, radius: f32) -> bool {
        self.planes.iter().all(|p| p.dot(center.extend(1.0)) >= -radius)
    }

    /// View depth scaled to 0..=65535, near to far.
    fn depth_key(&self, p: Vec3) -> u16 {
        // A float to int cast saturates, so points behind the camera become 0.
        ((p - self.eye).dot(self.forward) / self.z_far * 65535.0) as u16
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DrawItem {
    pub mesh: MeshHandle,
    pub material: MaterialHandle,
    /// Affine: translation, rotation, positive scale. A negative scale turns the mesh inside out, and
    /// shear can make the culling sphere too small.
    pub transform: Mat4,
}

/// Fixed-capacity list the caller refills every frame.
pub struct DrawList {
    items: Vec<DrawItem>,
    capacity: usize,
}

impl DrawList {
    pub fn with_capacity(capacity: usize) -> Self {
        Self { items: Vec::with_capacity(capacity), capacity }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// E0404 when the list is full; it never grows.
    pub fn push(&mut self, item: DrawItem) -> Result<(), AngineError> {
        if self.items.len() == self.capacity {
            let n = self.capacity.to_string();
            return Err(AngineError::new(error::RESOURCE_POOL_FULL, "draw list", format!("{n} + 1"), n));
        }
        self.items.push(item);
        Ok(())
    }
}

/// `submitted = instances + culled + rejected`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FrameStats {
    pub submitted: u32,
    pub culled: u32,
    /// Not drawn: stale handle, or more visible items than `RenderConfig::max_instances`.
    pub rejected: u32,
    pub instances: u32,
    pub draw_calls: u32,
    pub triangles: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct GpuInstance {
    /// Rows of the 3x4 world matrix.
    rows: [[f32; 4]; 3],
    /// Texture layer, tint rg, tint ba (half floats), flags.
    material: [u32; 4],
}
const _: () = assert!(size_of::<GpuInstance>() == 64);

#[derive(Clone, Copy)]
struct Visible {
    mesh: MeshHandle,
    material: MaterialHandle,
    instance: GpuInstance,
}

#[derive(Clone, Copy)]
pub(crate) struct Batch {
    order: u64,
    /// First entry of this batch in the sorted key list.
    start: u32,
    pub texture_set: vk::DescriptorSet,
    pub index_count: u32,
    pub first_index: u32,
    pub vertex_offset: i32,
    pub first_instance: u32,
    pub instance_count: u32,
}

pub(crate) struct Batcher {
    max_instances: usize,
    visible: Vec<Visible>,
    /// (sort key, index into `visible`).
    keys: Vec<(u64, u32)>,
    batches: Vec<Batch>,
    /// `FRAMES_IN_FLIGHT` slots of `max_instances` instances, always mapped.
    pub ring: GpuBuffer,
}

impl Batcher {
    pub fn new(device: &Device, allocator: &mut GpuAllocator, max_instances: usize) -> Result<Self, AngineError> {
        let bytes = (max_instances * FRAMES_IN_FLIGHT * size_of::<GpuInstance>()) as u64;
        let usage = vk::BufferUsageFlags::VERTEX_BUFFER;
        Ok(Self {
            max_instances,
            visible: Vec::with_capacity(max_instances),
            keys: Vec::with_capacity(max_instances),
            batches: Vec::with_capacity(max_instances),
            ring: allocator.create_buffer(device, bytes, usage, MemoryKind::Upload, "instance ring")?,
        })
    }

    pub fn slot_offset(&self, slot: usize) -> u64 {
        (slot * self.max_instances * size_of::<GpuInstance>()) as u64
    }

    pub fn batches(&self) -> &[Batch] {
        &self.batches
    }

    /// Builds this frame's batches and writes the instances of `slot`, whose fence must have been waited on.
    ///
    /// Equal mesh + material become one instanced draw. Batches are ordered by texture array (the only
    /// state that changes between draws), then by their nearest instance, front to back.
    pub fn prepare(&mut self, slot: usize, camera: &Camera, list: &DrawList, resources: &ResourceStore) -> FrameStats {
        self.visible.clear();
        self.keys.clear();
        self.batches.clear();
        let mut stats = FrameStats { submitted: list.len() as u32, ..FrameStats::default() };

        for item in &list.items {
            let Some((mesh, material, texture)) = resources.lookup(item) else {
                stats.rejected += 1;
                continue;
            };
            let m = &item.transform;
            let center = m.transform_point3(mesh.sphere_center);
            let scale_squared = [m.x_axis, m.y_axis, m.z_axis].map(|a| a.truncate().length_squared());
            let radius = mesh.sphere_radius * scale_squared.into_iter().fold(0.0, f32::max).sqrt();
            if !camera.sphere_visible(center, radius) {
                stats.culled += 1;
                continue;
            }
            if self.visible.len() == self.max_instances {
                stats.rejected += 1;
                continue;
            }
            let key = u64::from(texture.slot) << 48
                | u64::from(mesh.sort_id) << 32
                | u64::from(material.sort_id) << 16
                | u64::from(camera.depth_key(center));
            self.keys.push((key, self.visible.len() as u32));
            self.visible.push(Visible {
                mesh: item.mesh,
                material: item.material,
                instance: GpuInstance { rows: [0, 1, 2].map(|i| m.row(i).to_array()), material: material.gpu },
            });
        }

        // In-place sorts, no allocation.
        self.keys.sort_unstable();
        let mut start = 0;
        while start < self.keys.len() {
            let (key, first) = self.keys[start];
            let head = self.visible[first as usize];
            // Handles decide, not the key: sort ids can repeat after 65536 creations.
            let same = |&(_, i): &(u64, u32)| {
                let v = &self.visible[i as usize];
                v.mesh == head.mesh && v.material == head.material
            };
            let count = self.keys[start..].iter().take_while(|k| same(k)).count();
            let item = DrawItem { mesh: head.mesh, material: head.material, transform: Mat4::IDENTITY };
            let (mesh, _, texture) = resources.lookup(&item).expect("looked up above");
            let (texture_bits, mesh_material, depth) = (key >> 48, (key >> 16) & 0xFFFF_FFFF, key & 0xFFFF);
            self.batches.push(Batch {
                order: texture_bits << 48 | depth << 32 | mesh_material,
                start: start as u32,
                texture_set: texture.set,
                index_count: mesh.index_count,
                first_index: mesh.first_index,
                vertex_offset: mesh.first_vertex as i32,
                first_instance: 0,
                instance_count: count as u32,
            });
            stats.triangles += u64::from(mesh.index_count / 3) * count as u64;
            start += count;
        }
        self.batches.sort_unstable_by_key(|b| b.order);

        // SAFETY: the ring is mapped, holds `max_instances` instances per slot, and the GPU is done with `slot`.
        // `GpuInstance` is plain floats and integers, and slab offsets are aligned far beyond its 4 bytes.
        let out = unsafe {
            let first = self.ring.memory.mapped.cast::<GpuInstance>().add(slot * self.max_instances);
            std::slice::from_raw_parts_mut(first, self.max_instances)
        };
        let mut next = 0;
        for b in &mut self.batches {
            b.first_instance = next as u32;
            for &(_, i) in &self.keys[b.start as usize..][..b.instance_count as usize] {
                out[next] = self.visible[i as usize].instance;
                next += 1;
            }
        }
        stats.instances = next as u32;
        stats.draw_calls = self.batches.len() as u32;
        stats
    }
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
