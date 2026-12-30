use crate::core::error::{self, EngineError};
use serde::Deserialize;
use std::path::Path;

#[derive(Clone, Copy, Deserialize)]
pub(super) enum Shape {
    Point,
    Sphere(f32),
    Box([f32; 3]),
    Cone(f32),
    Weather([f32; 3]),
}
#[derive(Clone, Copy, Deserialize)]
pub(super) enum Emission {
    Rate(u32),
    Burst(u32),
}
#[derive(Clone, Copy, Deserialize)]
pub(super) enum Blend {
    Alpha,
    Additive,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Effect {
    pub(super) emission: Emission,
    pub(super) shape: Shape,
    pub(super) life: [f32; 2],
    pub(super) speed: [f32; 2],
    pub(super) direction: [f32; 3],
    pub(super) gravity: f32,
    pub(super) drag: f32,
    pub(super) wind: [f32; 3],
    pub(super) curl: f32,
    pub(super) size: Vec<(f32, f32)>,
    pub(super) colour: Vec<(f32, [f32; 4])>,
    pub(super) rotation: [f32; 2],
    pub(super) spin: [f32; 2],
    pub(super) layer: u16,
    pub(super) frames: u16,
    pub(super) blend: Blend,
    pub(super) fade: [f32; 2],
    pub(super) floor: Option<f32>,
    pub(super) priority: u8,
    pub(super) radius: f32,
}
impl Default for Effect {
    fn default() -> Self {
        Self {
            emission: Emission::Burst(1),
            shape: Shape::Point,
            life: [1.; 2],
            speed: [0.; 2],
            direction: [0., 1., 0.],
            gravity: 0.,
            drag: 0.,
            wind: [0.; 3],
            curl: 0.,
            size: vec![(0., 0.1)],
            colour: vec![(0., [1.; 4])],
            rotation: [0.; 2],
            spin: [0.; 2],
            layer: 0,
            frames: 1,
            blend: Blend::Alpha,
            fade: [40., 60.],
            floor: None,
            priority: 1,
            radius: 3.,
        }
    }
}
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<_> = (0..=b.len()).collect();
    for x in a.bytes() {
        let mut diag = row[0];
        row[0] += 1;
        for (i, y) in b.bytes().enumerate() {
            let v = (diag + usize::from(x != y)).min(1 + row[i].min(row[i + 1]));
            diag = std::mem::replace(&mut row[i + 1], v);
        }
    }
    row[b.len()]
}
fn curve_ok<T>(v: &[(f32, T)]) -> bool {
    (1..=4).contains(&v.len()) && v.iter().all(|k| (0.0..=1.).contains(&k.0)) && v.windows(2).all(|p| p[0].0 < p[1].0)
}
impl Effect {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, Vec<EngineError>> {
        let name = path.as_ref().display().to_string();
        let s = std::fs::read_to_string(&path)
            .map_err(|e| vec![EngineError::new(error::PARTICLE_DATA, &name, e.to_string(), "readable RON")])?;
        Self::parse(&name, &s)
    }
    pub fn parse(name: &str, s: &str) -> Result<Self, Vec<EngineError>> {
        let e: Self = crate::core::data_ron().from_str(s).map_err(|err| {
            use ron::error::Error::*;
            let nearest = match &err.code {
                NoSuchStructField { expected, found, .. } | NoSuchEnumVariant { expected, found, .. } => {
                    expected.iter().min_by_key(|v| distance(found, v)).copied()
                }
                _ => None,
            };
            vec![EngineError::new(error::PARTICLE_DATA, name, err.to_string(), nearest.unwrap_or("valid effect RON"))]
        })?;
        let mut errors = vec![];
        let mut check = |ok: bool, field: &str, limit: &str| {
            if !ok {
                errors.push(EngineError::new(error::PARTICLE_VALUE, name, field, limit))
            }
        };
        let positive = |v: f32| v.is_finite() && v > 0.;
        let range = |[a, b]: [f32; 2]| a.is_finite() && b.is_finite() && a <= b;
        check(
            match e.emission {
                Emission::Rate(n) => n > 0 && !matches!(e.shape, Shape::Weather(_)),
                Emission::Burst(n) => n > 0,
            },
            "emission",
            "positive count, Burst for Weather",
        );
        check(
            match e.shape {
                Shape::Point => true,
                Shape::Cone(a) => (0.0..=std::f32::consts::PI).contains(&a),
                Shape::Sphere(r) => positive(r),
                Shape::Box(h) | Shape::Weather(h) => h.into_iter().all(positive),
            },
            "shape",
            "positive extents or cone angle 0..pi",
        );
        check(range(e.life) && e.life[0] > 0. && e.life[1] <= 3600., "life", "0 < min <= max <= 3600");
        check(range(e.speed) && e.speed[0] >= 0., "speed", "0 <= min <= max");
        check(positive(glam::Vec3::from(e.direction).length_squared()), "direction", "finite nonzero vector");
        check(e.drag.is_finite() && e.drag >= 0., "drag", "finite >= 0");
        check(
            e.gravity.is_finite()
                && e.wind.into_iter().all(f32::is_finite)
                && e.curl.is_finite()
                && e.floor.is_none_or(f32::is_finite),
            "gravity/wind/curl/floor",
            "finite",
        );
        check(range(e.rotation) && range(e.spin), "rotation/spin", "finite min <= max");
        check(
            e.frames > 0 && e.layer.checked_add(e.frames.saturating_sub(1)).is_some(),
            "frames",
            "positive, final layer <= 65535",
        );
        check(
            range(e.fade) && e.fade[0] >= 0. && e.fade[0] < e.fade[1] && positive(e.radius),
            "fade/radius",
            "0 <= start < end, positive radius",
        );
        check(
            curve_ok(&e.size) && e.size.iter().all(|k| k.1.is_finite() && k.1 >= 0.),
            "size",
            "1..4 ordered keys in 0..1, nonnegative size",
        );
        check(
            curve_ok(&e.colour) && e.colour.iter().all(|k| k.1.iter().all(|v| (0.0..=1.).contains(v))),
            "colour",
            "1..4 ordered keys in 0..1, RGBA in 0..1",
        );
        if errors.is_empty() { Ok(e) } else { Err(errors) }
    }
}
