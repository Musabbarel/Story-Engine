//! Planar reflections (`MaterialDesc::mirror`): which surface gets the picture of this frame, and the view from
//! behind it.

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};

use crate::render::resource::{Facing, ResourceStore};
use crate::render::submit::{Camera, DrawList, sphere_inside};

/// What the picture in the mirrors contains. Can change every frame.
#[derive(Clone, Copy, Debug)]
pub struct MirrorSettings {
    /// Meters from the eye over the mirror to an object; objects farther away are left out. 0 = no picture: mirrors
    /// then show `Environment::reflection` or the sky.
    pub max_distance: f32,
    /// As `Renderer::lod_pixels`, for the picture. Higher = coarser.
    pub lod_pixels: f32,
}

impl Default for MirrorSettings {
    fn default() -> Self {
        Self { max_distance: 100.0, lod_pixels: 150.0 }
    }
}

/// Closer to the plane than this, the eye sees nothing of the surface, and the depth of the picture has no precision.
const LEAST_HEIGHT: f32 = 0.01;
/// What lies in the plane itself, and so the mirror, is cut off.
const CLIP: f32 = 0.002;
/// Planes compared per frame. When more are in view, the largest ones count.
const CANDIDATES: usize = 8;
/// The last choice stays until another one is this much larger, so that two mirrors of one size do not take turns.
const KEEP: f32 = 1.25;

pub(crate) struct MirrorView {
    /// The eye behind the mirror. Things in front of the mirror are where their mirror image is on screen; what is
    /// behind the mirror has a depth below 0.
    pub camera: Camera,
    /// Unit normal towards the eye; `dot(plane, (p, 1))` = meters in front of it.
    pub plane: Vec4,
    /// Pixels of the target: x, y, width, height.
    pub rect: [u32; 4],
    planes: [Vec4; 5],
    max_distance: f32,
}

#[derive(Clone, Copy)]
struct Candidate {
    plane: Vec4,
    /// On screen, -1 to 1.
    min: Vec2,
    max: Vec2,
}

impl Candidate {
    fn area(&self) -> f32 {
        (self.max - self.min).element_product()
    }
}

fn same(a: Vec4, b: Vec4) -> bool {
    a.truncate().dot(b.truncate()) > 0.9999 && (a.w - b.w).abs() < 0.01
}

/// Plane of the mirror surface that `eye` sees, if it sees one: the side with the largest triangle, or the one
/// opposite. A flat mesh has none there, unless it is double sided.
fn surface(facings: &[Facing; 3], transform: &Mat4, double_sided: bool, eye: Vec3) -> Option<Vec4> {
    let m = Mat3::from_mat4(*transform);
    let normals = m.inverse().transpose();
    // Areas turn with the same matrix, up to a common factor.
    let size = |f: &Facing| (normals * f.area).length_squared();
    let f = facings.iter().reduce(|a, b| if size(b) > size(a) * 1.0001 { b } else { a })?;
    let n = f.area.try_normalize()?;
    let plane = |n: Vec3, along: f32| {
        let normal = (normals * n).try_normalize()?;
        let plane = normal.extend(-normal.dot(transform.transform_point3(n * along)));
        (plane.dot(eye.extend(1.0)) >= LEAST_HEIGHT).then_some(plane)
    };
    let one_side = f.high - f.low < 1e-3 && !double_sided;
    plane(n, f.high).or_else(|| if one_side { None } else { plane(-n, -f.low) })
}

/// Rectangle on screen around the part of a box that is in front of the eye.
fn screen_rect(view_proj: &Mat4, z_near: f32, corners: &[Vec3; 8]) -> Option<(Vec2, Vec2)> {
    let points = corners.map(|p| *view_proj * p.extend(1.0));
    let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    let mut add = |p: Vec4| {
        let at = p.truncate().truncate() / p.w;
        (min, max) = (min.min(at), max.max(at));
    };
    for (i, &a) in points.iter().enumerate() {
        if a.w >= z_near {
            add(a);
        }
        // The edges to corners with one more bit.
        for b in [1, 2, 4].iter().filter(|&&bit| i & bit == 0).map(|bit| points[i | bit]) {
            if (a.w >= z_near) != (b.w >= z_near) {
                add(a.lerp(b, (z_near - a.w) / (b.w - a.w)));
            }
        }
    }
    let (min, max) = (min.max(Vec2::NEG_ONE), max.min(Vec2::ONE));
    min.cmplt(max).all().then_some((min, max))
}

/// The view for the mirror that covers most of the screen, or `None` without one in view: then there is no pass.
/// Mirrors in one plane count together. `last` = the plane of the frame before.
pub(crate) fn find(
    camera: &Camera,
    list: &DrawList,
    resources: &ResourceStore,
    settings: &MirrorSettings,
    last: Option<Vec4>,
    target: (u32, u32),
) -> Option<MirrorView> {
    if settings.max_distance <= 0.0 {
        return None;
    }
    let mut found: [Option<Candidate>; CANDIDATES] = [None; CANDIDATES];
    for item in list.items() {
        let Some((mesh, material)) = resources.lookup(item.mesh, item.material) else { continue };
        if !material.mirror || !item.seen() || item.held {
            continue;
        }
        let Some(plane) = surface(&mesh.facings, &item.transform, material.double_sided, camera.eye) else { continue };
        let corners = std::array::from_fn(|i| {
            let pick = |bit: usize, a: f32, b: f32| if i & bit == 0 { a } else { b };
            let (a, b) = (mesh.box_min, mesh.box_max);
            item.transform.transform_point3(Vec3::new(pick(1, a.x, b.x), pick(2, a.y, b.y), pick(4, a.z, b.z)))
        });
        let Some((min, max)) = screen_rect(&camera.view_proj, camera.z_near, &corners) else { continue };
        let new = Candidate { plane, min, max };
        if let Some(c) = found.iter_mut().flatten().find(|c| same(c.plane, plane)) {
            (c.min, c.max) = (c.min.min(min), c.max.max(max));
            continue;
        }
        let area = |c: &Option<Candidate>| c.as_ref().map_or(0.0, Candidate::area);
        let least = found.iter_mut().min_by(|a, b| area(a).total_cmp(&area(b))).expect("more than 0 places");
        if new.area() > area(least) {
            *least = Some(new);
        }
    }
    let mut best: Option<(f32, Candidate)> = None;
    for c in found.into_iter().flatten() {
        let score = c.area() * if last.is_some_and(|l| same(l, c.plane)) { KEEP } else { 1.0 };
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, c));
        }
    }
    best.and_then(|(_, c)| MirrorView::new(camera, c.plane, (c.min, c.max), settings.max_distance, target))
}

impl MirrorView {
    /// `rect` = where the mirror is on screen, -1 to 1.
    fn new(camera: &Camera, plane: Vec4, rect: (Vec2, Vec2), max_distance: f32, target: (u32, u32)) -> Option<Self> {
        // Whole pixels, with some room for the bumps of the surface.
        let (w, h) = (target.0 as f32, target.1 as f32);
        let room = 2.0 + h / 64.0;
        let pixels = |v: f32, side: f32| (v * 0.5 + 0.5) * side;
        let from = |v: f32, side: f32| (pixels(v, side) - room).floor().max(0.0) as u32;
        let to = |v: f32, side: f32| (pixels(v, side) + room).ceil().min(side) as u32;
        let (x0, y0, x1, y1) = (from(rect.0.x, w), from(rect.0.y, h), to(rect.1.x, w), to(rect.1.y, h));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let ndc = |v: u32, side: f32| v as f32 / side * 2.0 - 1.0;
        let (min, max) = (Vec2::new(ndc(x0, w), ndc(y0, h)), Vec2::new(ndc(x1, w), ndc(y1, h)));

        let mut camera = camera.mirrored(plane);
        let [x, y, _, w] = [0, 1, 2, 3].map(|i| camera.view_proj.row(i));
        // The near plane becomes the mirror (Lengyel, oblique clipping). Seen from the eye, the distance in front of
        // the mirror grows at most this fast with the depth; divided by it, no depth reaches 1.
        let normal = plane.truncate();
        let steepest = [min, Vec2::new(max.x, min.y), Vec2::new(min.x, max.y), max]
            .map(|p| normal.dot(camera.forward + camera.ray_right * p.x + camera.ray_down * p.y))
            .into_iter()
            .fold(0.0, f32::max);
        if steepest < 1e-4 {
            return None;
        }
        let z = (plane - Vec4::W * CLIP) / steepest;
        camera.view_proj = Mat4::from_cols(x, y, z, w).transpose();
        let planes = [x - w * min.x, w * max.x - x, y - w * min.y, w * max.y - y, z].map(|p| p / p.truncate().length());
        Some(Self { camera, plane, rect: [x0, y0, x1 - x0, y1 - y0], planes, max_distance })
    }

    pub fn sees(&self, center: Vec3, radius: f32) -> bool {
        center.distance(self.camera.eye) - radius < self.max_distance && sphere_inside(&self.planes, center, radius)
    }

    /// Whether a part of the box is in front of the mirror.
    pub fn in_front(&self, transform: &Mat4, min: Vec3, max: Vec3) -> bool {
        let n = self.plane.truncate();
        let middle = transform.transform_point3((min + max) * 0.5);
        let reach = (Mat3::from_mat4(*transform).transpose() * n).abs().dot((max - min) * 0.5);
        self.plane.dot(middle.extend(1.0)) + reach > CLIP
    }

    /// Mirror image of a point.
    pub fn image(&self, p: Vec3) -> Vec3 {
        p - self.plane.truncate() * 2.0 * self.plane.dot(p.extend(1.0))
    }

    /// Lookups from the center of the first to the center of the last pixel, 0 to 1.
    pub fn lookup_rect(&self, target: (u32, u32)) -> [f32; 4] {
        let [x, y, w, h] = self.rect.map(|v| v as f32);
        let (tw, th) = (target.0 as f32, target.1 as f32);
        [(x + 0.5) / tw, (y + 0.5) / th, (x + w - 0.5) / tw, (y + h - 0.5) / th]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: (u32, u32) = (320, 180);
    const ALL: (Vec2, Vec2) = (Vec2::NEG_ONE, Vec2::ONE);

    fn camera(eye: Vec3, target: Vec3) -> Camera {
        Camera::perspective(eye, target, Vec3::Y, 1.0, 16.0 / 9.0, 0.1, 100.0)
    }

    #[test]
    fn mirror_images_land_where_the_eye_sees_them() {
        // Floor, wall, and a leaning pane; the point and the eye are in front of each.
        let leaning = Vec3::new(0.2, 1.0, 0.5).normalize();
        for (normal, d) in [(Vec3::Y, 0.0), (Vec3::Z, 6.0), (leaning, 1.5)] {
            let eye = Vec3::new(0.3, 1.7, 2.0);
            let plane = normal.extend(d);
            let cam = camera(eye, Vec3::new(0.0, 0.2, -4.0));
            let v = MirrorView::new(&cam, plane, ALL, 50.0, TARGET).unwrap();
            for p in [Vec3::new(0.5, 1.0, -4.0), Vec3::new(-1.0, 2.0, -3.0)] {
                assert!(plane.dot(p.extend(1.0)) > 0.0);
                let image = v.image(p);
                assert!((plane.dot(image.extend(1.0)) + plane.dot(p.extend(1.0))).abs() < 1e-5);
                assert!((v.image(image) - p).length() < 1e-5);
                // The same pixel: the picture is read at the screen position of the surface.
                let (a, b) = (v.camera.view_proj * p.extend(1.0), cam.view_proj * image.extend(1.0));
                assert!((a.x / a.w - b.x / b.w).abs() < 1e-4 && (a.y / a.w - b.y / b.w).abs() < 1e-4, "{normal}");
                assert!((a.w - b.w).abs() < 1e-4);
            }
            assert!((v.camera.eye - v.image(eye)).length() < 1e-5);
            // The ray of a pixel is the mirrored one: the sky depends on it.
            let ray = cam.forward + cam.ray_right * 0.4 - cam.ray_down * 0.3;
            let mirrored = v.camera.forward + v.camera.ray_right * 0.4 - v.camera.ray_down * 0.3;
            assert!((ray - 2.0 * normal * ray.dot(normal) - mirrored).length() < 1e-5);
        }
    }

    #[test]
    fn the_mirror_plane_clips_and_far_things_stay_in_the_depth_range() {
        let cam = camera(Vec3::new(0.0, 1.7, 0.0), Vec3::new(0.0, 1.0, -5.0));
        let v = MirrorView::new(&cam, Vec3::Y.extend(0.0), ALL, 50.0, TARGET).unwrap();
        let depth = |p: Vec3| {
            let c = v.camera.view_proj * p.extend(1.0);
            c.z / c.w
        };
        assert!(depth(Vec3::new(0.0, -0.01, -5.0)) < 0.0, "below the floor");
        assert!(depth(Vec3::new(0.0, 0.0, -5.0)) < 0.0, "the floor itself");
        // Along every ray on screen that leaves the floor; the corners are the steepest ones.
        let mut rays = 0;
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0), (0.0, 0.0)] {
            let ray = v.camera.forward + v.camera.ray_right * x + v.camera.ray_down * y;
            if ray.y <= 0.0 {
                continue;
            }
            rays += 1;
            let mut last = 0.0;
            for times in [1.01, 1.5, 5.0, 50.0, 1000.0] {
                let now = depth(v.camera.eye + ray * (-v.camera.eye.y / ray.y * times));
                assert!(now > last && now < 1.0, "{now} after {last}");
                last = now;
            }
        }
        assert!(rays >= 3);
        assert!(!v.sees(Vec3::new(0.0, -2.0, -5.0), 1.0), "under the floor");
        assert!(v.sees(Vec3::new(0.0, 2.0, -5.0), 1.0));
        assert!(!v.sees(Vec3::new(0.0, 2.0, -60.0), 1.0), "beyond max_distance");
    }

    #[test]
    fn screen_rect_cuts_what_is_behind_the_eye() {
        let cam = camera(Vec3::new(0.0, 1.7, 0.0), Vec3::new(0.0, 1.7, -5.0));
        let slab = |min: Vec3, max: Vec3| {
            let corners =
                std::array::from_fn(|i| Vec3::select(glam::BVec3::new(i & 1 == 0, i & 2 == 0, i & 4 == 0), min, max));
            screen_rect(&cam.view_proj, 0.1, &corners)
        };
        // A floor all around the eye: its horizon is above the lower edge, below the middle.
        let (min, max) = slab(Vec3::new(-50.0, 0.0, -50.0), Vec3::new(50.0, 0.0, 50.0)).unwrap();
        assert!(min.y > 0.0 && min.y < 0.1 && max.y == 1.0, "{min} {max}");
        assert!(slab(Vec3::new(-1.0, 0.0, 1.0), Vec3::new(1.0, 2.0, 5.0)).is_none(), "behind");
        assert!(slab(Vec3::new(30.0, 0.0, -5.0), Vec3::new(31.0, 2.0, -4.0)).is_none(), "beside");
    }
}
