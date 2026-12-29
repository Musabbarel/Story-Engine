mod bodies;
mod character;
mod queries;

use glam::{EulerRot, Quat, Vec3};

use super::*;

/// SplitMix64: fixed seed, same scenes on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn range(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * ((self.next() >> 40) as f32 / (1u64 << 24) as f32)
    }
    fn vec(&mut self, size: f32) -> Vec3 {
        Vec3::new(self.range(-size, size), self.range(-size, size), self.range(-size, size))
    }
    fn pose(&mut self, size: f32) -> Pose {
        let turn = Quat::from_euler(EulerRot::XYZ, self.range(0.0, 6.3), self.range(0.0, 6.3), self.range(0.0, 6.3));
        // Axis-aligned poses are the degenerate case for GJK and EPA, so they are common here.
        Pose::new(self.vec(size), if self.next() % 3 == 0 { Quat::IDENTITY } else { turn })
    }
    fn shape(&mut self) -> Shape {
        match self.next() % 4 {
            0 => Shape::sphere(self.range(0.05, 1.0)),
            1 => {
                let r = self.range(0.05, 0.6);
                Shape::capsule(r, 2.0 * r + self.range(0.0, 2.0))
            }
            2 => Shape::cuboid(Vec3::new(self.range(0.05, 1.5), self.range(0.05, 1.5), self.range(0.05, 1.5))),
            _ => loop {
                let n = 4 + (self.next() % 12) as usize;
                let points: Vec<Vec3> = (0..n).map(|_| self.vec(1.0)).collect();
                if let Ok(s) = Shape::hull(&points) {
                    break Ok(s);
                }
            },
        }
        .unwrap()
    }
    fn collider(&mut self, id: u32, size: f32) -> Collider {
        let mut c = Collider::new(id, self.shape(), self.pose(size));
        c.layers = Layers(1 << (self.next() % 3));
        c.surface = SurfaceId(id as u16);
        c
    }
    fn triangle(&mut self, size: f32) -> Triangle {
        let at = self.vec(size);
        // Mostly small, some as large as a level floor, some thin as a wire.
        let (long, wide) = [(2.5, 2.5), (2.5, 2.5), (2.5, 2.5), (80.0, 80.0), (4.0, 1e-3)][(self.next() % 5) as usize];
        let edge = self.vec(long);
        let third = at + edge * self.range(0.0, 1.0) + self.vec(wide);
        let mut t = Triangle::new(at, at + edge, third);
        t.layers = Layers(1 << (self.next() % 3));
        t
    }
}

fn quad(out: &mut Vec<Triangle>, a: Vec3, b: Vec3, c: Vec3, d: Vec3) {
    out.push(Triangle::new(a, b, c));
    out.push(Triangle::new(a, c, d));
}

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}
